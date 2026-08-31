// OpenCode adapter — wraps the `opencode` command-line tool.
//
// Role in the workflow: **reviewer** (read-only).
//
// Exposed operations:
//   - `validate_changes` – ask OpenCode to review a set of file changes.
//   - `run_tests`        – ask OpenCode to execute the project's test suite
//                          and report results.

use super::{AdapterError, AdapterResult, IssueSeverity, TestResult, ValidationIssue,
            ValidationResult};
use crate::models::{Step, Task};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Adapter struct
// ---------------------------------------------------------------------------

/// Adapter for the `opencode` reviewer agent.
///
/// All operations are read-only: OpenCode analyses artefacts and runs tests
/// but does not write files.
#[derive(Debug, Clone)]
pub struct OpenCodeAdapter {
    /// Path (or name) of the `opencode` binary.
    pub cli_bin: String,

    /// Optional extra environment variables forwarded to every `opencode`
    /// invocation (e.g. `OPENCODE_API_KEY`).
    pub extra_env: HashMap<String, String>,

    /// Working directory for CLI invocations (typically the repository root).
    pub working_dir: Option<String>,
}

impl Default for OpenCodeAdapter {
    fn default() -> Self {
        Self {
            cli_bin: "opencode".to_string(),
            extra_env: HashMap::new(),
            working_dir: None,
        }
    }
}

impl OpenCodeAdapter {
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

/// Input to `validate_changes`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidateChangesInput {
    pub task: Task,
    pub step: Step,
    /// File paths (relative to `working_dir`) to review.
    pub changed_files: Vec<String>,
    /// Acceptance criteria to validate against (if available).
    pub acceptance_criteria: Vec<String>,
    /// Any additional review instructions.
    pub context: HashMap<String, String>,
}

/// Input to `run_tests`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunTestsInput {
    pub task: Task,
    pub step: Step,
    /// Optional glob patterns selecting which tests to run.
    /// An empty list means "run all tests".
    pub test_filter: Vec<String>,
    /// Additional environment variables to set during the test run.
    pub test_env: HashMap<String, String>,
    /// Maximum time (seconds) before the test run is considered timed out.
    /// `None` means no explicit timeout is passed to the CLI.
    pub timeout_secs: Option<u64>,
}

// ---------------------------------------------------------------------------
// Core adapter methods
// ---------------------------------------------------------------------------

impl OpenCodeAdapter {
    // ------------------------------------------------------------------
    // validate_changes
    // ------------------------------------------------------------------

    /// Invoke `opencode validate` and return a structured `ValidationResult`.
    ///
    /// CLI contract:
    ///   ```text
    ///   opencode validate --task-json '<json>'  --step-json '<json>'
    ///                     --files-json '<json>' [--criteria-json '<json>']
    ///                     [--context-json '<json>'] --output-format json
    ///   ```text
    ///   Exit 0 on success; stdout is a JSON `ValidationResult`.
    ///   Exit non-zero if validation *fails* (issues found) OR if the process
    ///   itself errored.  The adapter distinguishes these via JSON parsing.
    pub fn validate_changes(
        &self,
        input: &ValidateChangesInput,
    ) -> AdapterResult<ValidationResult> {
        let task_json =
            serde_json::to_string(&input.task).map_err(|e| AdapterError::Other(e.to_string()))?;

        let step_json =
            serde_json::to_string(&input.step).map_err(|e| AdapterError::Other(e.to_string()))?;

        let files_json = serde_json::to_string(&input.changed_files)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let criteria_json = serde_json::to_string(&input.acceptance_criteria)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let context_json = serde_json::to_string(&input.context)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let args = vec![
            "validate",
            "--task-json",
            &task_json,
            "--step-json",
            &step_json,
            "--files-json",
            &files_json,
            "--criteria-json",
            &criteria_json,
            "--context-json",
            &context_json,
            "--output-format",
            "json",
        ];

        // opencode may exit non-zero even when it successfully reports
        // validation failures.  We capture the raw output regardless of exit
        // code and let the JSON decide success vs. failure.
        let raw = run_opencode_tolerant(&self.cli_bin, &args, &self.working_dir, &self.extra_env)?;
        parse_validation_result(&raw, &self.cli_bin)
    }

    // ------------------------------------------------------------------
    // run_tests
    // ------------------------------------------------------------------

    /// Invoke `opencode run-tests` and return a structured `TestResult`.
    ///
    /// CLI contract:
    ///   ```text
    ///   opencode run-tests --task-json '<json>' --step-json '<json>'
    ///                      [--filter-json '<json>'] [--timeout <secs>]
    ///                      --output-format json
    ///   ```text
    ///   Exit 0 on success (all tests pass); stdout is a JSON `TestResult`.
    ///   Exit non-zero on test failures or process errors.
    pub fn run_tests(&self, input: &RunTestsInput) -> AdapterResult<TestResult> {
        let task_json =
            serde_json::to_string(&input.task).map_err(|e| AdapterError::Other(e.to_string()))?;

        let step_json =
            serde_json::to_string(&input.step).map_err(|e| AdapterError::Other(e.to_string()))?;

        let filter_json = serde_json::to_string(&input.test_filter)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let mut args = vec![
            "run-tests",
            "--task-json",
            &task_json,
            "--step-json",
            &step_json,
            "--filter-json",
            &filter_json,
            "--output-format",
            "json",
        ];

        // Build the timeout arg outside the vec so the String lives long enough.
        let timeout_str;
        if let Some(secs) = input.timeout_secs {
            timeout_str = secs.to_string();
            args.push("--timeout");
            args.push(&timeout_str);
        }

        // Merge task + test env.
        let mut env = self.extra_env.clone();
        for (k, v) in &input.test_env {
            env.insert(k.clone(), v.clone());
        }

        // opencode exits non-zero when tests fail, so use tolerant runner.
        let raw = run_opencode_tolerant(&self.cli_bin, &args, &self.working_dir, &env)?;
        parse_test_result(&raw, &self.cli_bin)
    }
}

// ---------------------------------------------------------------------------
// Tolerant runner — captures stdout even on non-zero exit
// ---------------------------------------------------------------------------

/// Run `opencode` and return `stdout` regardless of exit code.
///
/// Unlike `run_command`, this helper does **not** return an error for non-zero
/// exit codes, because `opencode validate` and `opencode run-tests` legitimately
/// exit non-zero when they find issues/failures.  An `Err` is returned only
/// when the process cannot be launched at all.
fn run_opencode_tolerant(
    bin: &str,
    args: &[&str],
    working_dir: &Option<String>,
    env: &HashMap<String, String>,
) -> AdapterResult<String> {
    let mut cmd = std::process::Command::new(bin);
    cmd.args(args);

    if let Some(dir) = working_dir {
        cmd.current_dir(dir);
    }

    for (k, v) in env {
        cmd.env(k, v);
    }

    let output = cmd.output().map_err(|e| AdapterError::LaunchFailed {
        cmd: bin.to_string(),
        source: e,
    })?;

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

// ---------------------------------------------------------------------------
// Output parsers
// ---------------------------------------------------------------------------

fn parse_validation_result(raw: &str, cmd: &str) -> AdapterResult<ValidationResult> {
    // Full JSON.
    if let Ok(r) = serde_json::from_str::<ValidationResult>(raw) {
        return Ok(r);
    }

    // Envelope.
    #[derive(Deserialize)]
    struct Envelope {
        data: Option<ValidationResult>,
        result: Option<ValidationResult>,
    }
    if let Ok(env) = serde_json::from_str::<Envelope>(raw) {
        if let Some(r) = env.data.or(env.result) {
            return Ok(r);
        }
    }

    if raw.trim().is_empty() {
        return Err(AdapterError::ParseError {
            cmd: cmd.to_string(),
            reason: "empty output from opencode validate".to_string(),
        });
    }

    // Plain-text fallback: treat non-empty output as a single error issue and
    // mark validation as failed so the controller escalates appropriately.
    let first_line = raw.lines().next().unwrap_or("").to_string();
    Ok(ValidationResult {
        passed: false,
        issues: vec![ValidationIssue {
            severity: IssueSeverity::Error,
            file: None,
            line: None,
            message: first_line.clone(),
        }],
        summary: first_line,
    })
}

fn parse_test_result(raw: &str, cmd: &str) -> AdapterResult<TestResult> {
    // Full JSON.
    if let Ok(r) = serde_json::from_str::<TestResult>(raw) {
        return Ok(r);
    }

    // Envelope.
    #[derive(Deserialize)]
    struct Envelope {
        data: Option<TestResult>,
        result: Option<TestResult>,
    }
    if let Ok(env) = serde_json::from_str::<Envelope>(raw) {
        if let Some(r) = env.data.or(env.result) {
            return Ok(r);
        }
    }

    if raw.trim().is_empty() {
        return Err(AdapterError::ParseError {
            cmd: cmd.to_string(),
            reason: "empty output from opencode run-tests".to_string(),
        });
    }

    // Plain-text fallback: treat any non-empty output as a failed test run.
    Ok(TestResult {
        passed: false,
        total: 0,
        failed: 0,
        skipped: 0,
        output: raw.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_validation_result_passed_json() {
        let json = serde_json::json!({
            "passed": true,
            "issues": [],
            "summary": "All checks passed"
        });
        let result = parse_validation_result(&json.to_string(), "opencode").unwrap();
        assert!(result.passed);
        assert!(result.issues.is_empty());
    }

    #[test]
    fn parse_validation_result_with_issues() {
        let json = serde_json::json!({
            "passed": false,
            "issues": [
                {
                    "severity": "error",
                    "file": "src/main.rs",
                    "line": 42,
                    "message": "Unused variable `x`"
                }
            ],
            "summary": "1 error found"
        });
        let result = parse_validation_result(&json.to_string(), "opencode").unwrap();
        assert!(!result.passed);
        assert_eq!(result.issues.len(), 1);
        assert_eq!(result.issues[0].file.as_deref(), Some("src/main.rs"));
        assert_eq!(result.issues[0].line, Some(42));
    }

    #[test]
    fn parse_validation_result_plain_text_fallback() {
        let text = "FAIL: missing semicolon on line 5";
        let result = parse_validation_result(text, "opencode").unwrap();
        assert!(!result.passed);
        assert_eq!(result.issues.len(), 1);
        assert_eq!(result.issues[0].message, text);
    }

    #[test]
    fn parse_validation_result_empty_is_error() {
        assert!(parse_validation_result("", "opencode").is_err());
    }

    #[test]
    fn parse_test_result_passed_json() {
        let json = serde_json::json!({
            "passed": true,
            "total": 42,
            "failed": 0,
            "skipped": 2,
            "output": "test result: ok"
        });
        let result = parse_test_result(&json.to_string(), "opencode").unwrap();
        assert!(result.passed);
        assert_eq!(result.total, 42);
        assert_eq!(result.skipped, 2);
    }

    #[test]
    fn parse_test_result_failed_json() {
        let json = serde_json::json!({
            "passed": false,
            "total": 10,
            "failed": 3,
            "skipped": 0,
            "output": "3 tests failed"
        });
        let result = parse_test_result(&json.to_string(), "opencode").unwrap();
        assert!(!result.passed);
        assert_eq!(result.failed, 3);
    }

    #[test]
    fn parse_test_result_plain_text_fallback() {
        let text = "FAILED: 2 tests failed";
        let result = parse_test_result(text, "opencode").unwrap();
        assert!(!result.passed);
        assert_eq!(result.output, text);
    }

    #[test]
    fn parse_test_result_empty_is_error() {
        assert!(parse_test_result("", "opencode").is_err());
    }
}
