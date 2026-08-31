// Kilo adapter — wraps the `kilocode` command-line tool.
//
// Role in the workflow: **builder** (write access).
//
// Exposed operations:
//   - `execute_step`   – ask Kilo to execute a specific workflow step.
//   - `modify_files`   – ask Kilo to apply a set of file modifications.

use super::{AdapterError, AdapterResult, run_command};
use crate::models::{Step, Task};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Adapter struct
// ---------------------------------------------------------------------------

/// Adapter for the `kilocode` builder agent.
///
/// Kilo has **write access**: it can create, edit, and delete files in the
/// repository.  Every operation is logged so the workflow controller can track
/// exactly what changed.
#[derive(Debug, Clone)]
pub struct KiloAdapter {
    /// Path (or name) of the `kilocode` binary.
    pub cli_bin: String,

    /// Optional extra environment variables forwarded to every `kilocode`
    /// invocation (e.g. `KILO_API_KEY`).
    pub extra_env: HashMap<String, String>,

    /// Working directory for CLI invocations (typically the repository root).
    pub working_dir: Option<String>,
}

impl Default for KiloAdapter {
    fn default() -> Self {
        Self {
            cli_bin: "kilocode".to_string(),
            extra_env: HashMap::new(),
            working_dir: None,
        }
    }
}

impl KiloAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_bin(mut self, bin: impl Into<String>) -> Self {
        self.cli_bin = bin.into();
        self
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_env.insert(key.into(), value.into());
        self
    }

    pub fn with_working_dir(mut self, dir: impl Into<String>) -> Self {
        self.working_dir = Some(dir.into());
        self
    }
}

// ---------------------------------------------------------------------------
// Operation inputs / outputs
// ---------------------------------------------------------------------------

/// Input to `execute_step`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecuteStepInput {
    pub task: Task,
    pub step: Step,
    /// Any additional instructions or context hints for Kilo.
    pub context: HashMap<String, String>,
}

/// Outcome of a `execute_step` call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepExecutionResult {
    pub success: bool,
    /// Human-readable summary of what was done.
    pub summary: String,
    /// List of files that were created, modified, or deleted.
    pub changed_files: Vec<FileChange>,
    /// Non-fatal warnings emitted by Kilo.
    pub warnings: Vec<String>,
    /// Raw CLI stdout (preserved for audit).
    pub raw_output: String,
}

/// Describes a single file change produced by Kilo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub change_type: ChangeType,
    /// SHA-256 of the new file content (absent for deletions).
    pub sha256: Option<String>,
    /// Number of lines added (unified-diff perspective).
    pub lines_added: Option<u32>,
    /// Number of lines removed (unified-diff perspective).
    pub lines_removed: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeType {
    Created,
    Modified,
    Deleted,
    Renamed,
}

// ---------------------------------------------------------------------------
// Input to `modify_files`
// ---------------------------------------------------------------------------

/// A single file modification instruction passed to `modify_files`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileModification {
    /// Repository-relative path to the file.
    pub path: String,
    pub operation: FileOperation,
    /// New content (for `Create` and `Overwrite`).
    pub content: Option<String>,
    /// Unified diff to apply (for `Patch`).
    pub patch: Option<String>,
    /// Destination path (for `Rename`).
    pub rename_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOperation {
    /// Create a new file (fails if it already exists).
    Create,
    /// Overwrite an existing file with new content.
    Overwrite,
    /// Apply a unified diff patch to an existing file.
    Patch,
    /// Delete a file.
    Delete,
    /// Rename / move a file.
    Rename,
}

/// Input to `modify_files`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModifyFilesInput {
    pub task_id: String,
    pub step_id: Option<String>,
    pub modifications: Vec<FileModification>,
    /// When `true`, the adapter performs a dry-run and reports what *would*
    /// change without actually writing anything.
    pub dry_run: bool,
}

/// Result of `modify_files`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModifyFilesResult {
    pub success: bool,
    /// Whether this was a dry-run (no files actually changed).
    pub dry_run: bool,
    pub applied: Vec<FileChange>,
    pub failed: Vec<FailedModification>,
    pub raw_output: String,
}

/// A file modification that could not be applied.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailedModification {
    pub path: String,
    pub reason: String,
}

// ---------------------------------------------------------------------------
// Core adapter methods
// ---------------------------------------------------------------------------

impl KiloAdapter {
    // ------------------------------------------------------------------
    // execute_step
    // ------------------------------------------------------------------

    /// Invoke `kilocode execute-step` with full task + step context.
    ///
    /// CLI contract:
    ///   ```text
    ///   kilocode execute-step --task-json '<json>' --step-json '<json>'
    ///                         [--context-json '<json>'] --output-format json
    ///   ```text
    ///   Exit 0 on success; stdout is a JSON `StepExecutionResult`.
    pub fn execute_step(&self, input: &ExecuteStepInput) -> AdapterResult<StepExecutionResult> {
        let task_json =
            serde_json::to_string(&input.task).map_err(|e| AdapterError::Other(e.to_string()))?;

        let step_json =
            serde_json::to_string(&input.step).map_err(|e| AdapterError::Other(e.to_string()))?;

        let context_json = serde_json::to_string(&input.context)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let args = vec![
            "execute-step",
            "--task-json",
            &task_json,
            "--step-json",
            &step_json,
            "--context-json",
            &context_json,
            "--output-format",
            "json",
        ];

        let out = run_command(
            &self.cli_bin,
            &args,
            self.working_dir.as_deref(),
            Some(&self.extra_env),
        )?;

        parse_execution_result(&out.stdout, &self.cli_bin)
    }

    // ------------------------------------------------------------------
    // modify_files
    // ------------------------------------------------------------------

    /// Invoke `kilocode modify-files` with a batch of file-modification
    /// instructions.
    ///
    /// CLI contract:
    ///   ```text
    ///   kilocode modify-files --input-json '<json>' --output-format json
    ///                         [--dry-run]
    ///   ```text
    ///   Exit 0 on success; stdout is a JSON `ModifyFilesResult`.
    pub fn modify_files(&self, input: &ModifyFilesInput) -> AdapterResult<ModifyFilesResult> {
        let input_json =
            serde_json::to_string(input).map_err(|e| AdapterError::Other(e.to_string()))?;

        let mut args = vec![
            "modify-files",
            "--input-json",
            &input_json,
            "--output-format",
            "json",
        ];

        if input.dry_run {
            args.push("--dry-run");
        }

        let out = run_command(
            &self.cli_bin,
            &args,
            self.working_dir.as_deref(),
            Some(&self.extra_env),
        )?;

        parse_modify_result(&out.stdout, &self.cli_bin)
    }
}

// ---------------------------------------------------------------------------
// Output parsers
// ---------------------------------------------------------------------------

fn parse_execution_result(raw: &str, cmd: &str) -> AdapterResult<StepExecutionResult> {
    // Full JSON.
    if let Ok(r) = serde_json::from_str::<StepExecutionResult>(raw) {
        return Ok(r);
    }

    // Envelope.
    #[derive(Deserialize)]
    struct Envelope {
        data: Option<StepExecutionResult>,
        result: Option<StepExecutionResult>,
    }
    if let Ok(env) = serde_json::from_str::<Envelope>(raw) {
        if let Some(r) = env.data.or(env.result) {
            return Ok(r);
        }
    }

    if raw.trim().is_empty() {
        return Err(AdapterError::ParseError {
            cmd: cmd.to_string(),
            reason: "empty output from kilocode execute-step".to_string(),
        });
    }

    // Plain-text fallback — treat non-empty output as a success summary.
    Ok(StepExecutionResult {
        success: true,
        summary: raw.lines().next().unwrap_or("").to_string(),
        changed_files: Vec::new(),
        warnings: Vec::new(),
        raw_output: raw.to_string(),
    })
}

fn parse_modify_result(raw: &str, cmd: &str) -> AdapterResult<ModifyFilesResult> {
    if let Ok(r) = serde_json::from_str::<ModifyFilesResult>(raw) {
        return Ok(r);
    }

    if raw.trim().is_empty() {
        return Err(AdapterError::ParseError {
            cmd: cmd.to_string(),
            reason: "empty output from kilocode modify-files".to_string(),
        });
    }

    Ok(ModifyFilesResult {
        success: true,
        dry_run: false,
        applied: Vec::new(),
        failed: Vec::new(),
        raw_output: raw.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_execution_result_full_json() {
        let json = serde_json::json!({
            "success": true,
            "summary": "Step completed successfully",
            "changed_files": [
                {
                    "path": "src/lib.rs",
                    "change_type": "modified",
                    "sha256": "abc123",
                    "lines_added": 10,
                    "lines_removed": 2
                }
            ],
            "warnings": [],
            "raw_output": ""
        });
        let result = parse_execution_result(&json.to_string(), "kilocode").unwrap();
        assert!(result.success);
        assert_eq!(result.changed_files.len(), 1);
        assert_eq!(result.changed_files[0].path, "src/lib.rs");
    }

    #[test]
    fn parse_execution_result_plain_text_fallback() {
        let text = "Done. Created 3 files.";
        let result = parse_execution_result(text, "kilocode").unwrap();
        assert!(result.success);
        assert_eq!(result.summary, "Done. Created 3 files.");
        assert!(result.changed_files.is_empty());
    }

    #[test]
    fn parse_execution_result_empty_is_error() {
        assert!(parse_execution_result("", "kilocode").is_err());
    }

    #[test]
    fn parse_modify_result_full_json() {
        let json = serde_json::json!({
            "success": true,
            "dry_run": false,
            "applied": [
                {
                    "path": "README.md",
                    "change_type": "created",
                    "sha256": null,
                    "lines_added": null,
                    "lines_removed": null
                }
            ],
            "failed": [],
            "raw_output": ""
        });
        let result = parse_modify_result(&json.to_string(), "kilocode").unwrap();
        assert!(result.success);
        assert_eq!(result.applied.len(), 1);
    }

    #[test]
    fn parse_modify_result_empty_is_error() {
        assert!(parse_modify_result("", "kilocode").is_err());
    }
}
