// Kiro adapter — wraps the `kiro-cli` command-line tool.
//
// Role in the workflow: **planner** (read-only).
//
// Exposed operations:
//   - `analyze_task`            – ask Kiro to analyse a task description and
//                                 return a structured plan.
//   - `create_acceptance_criteria` – ask Kiro to generate acceptance criteria
//                                    for a task.

use super::{AcceptanceCriterion, AdapterError, AdapterResult, run_command};
use crate::models::{Step, Task};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Adapter struct
// ---------------------------------------------------------------------------

/// Adapter for the `kiro-cli` planner agent.
///
/// All operations are read-only: Kiro analyses and plans but never modifies
/// files directly.
#[derive(Debug, Clone)]
pub struct KiroAdapter {
    /// Path (or name) of the `kiro-cli` binary.  Defaults to `"kiro-cli"` so
    /// that the binary just needs to be on `PATH`.
    pub cli_bin: String,

    /// Optional extra environment variables forwarded to every `kiro-cli`
    /// invocation (e.g. `KIRO_API_KEY`).
    pub extra_env: HashMap<String, String>,

    /// Optional working directory for CLI invocations.
    pub working_dir: Option<String>,
}

impl Default for KiroAdapter {
    fn default() -> Self {
        Self {
            cli_bin: "kiro-cli".to_string(),
            extra_env: HashMap::new(),
            working_dir: None,
        }
    }
}

impl KiroAdapter {
    /// Create a new adapter with the default `kiro-cli` binary name.
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the binary path/name.
    pub fn with_bin(mut self, bin: impl Into<String>) -> Self {
        self.cli_bin = bin.into();
        self
    }

    /// Add an extra environment variable forwarded to every CLI call.
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_env.insert(key.into(), value.into());
        self
    }

    /// Set the working directory for CLI invocations.
    pub fn with_working_dir(mut self, dir: impl Into<String>) -> Self {
        self.working_dir = Some(dir.into());
        self
    }
}

// ---------------------------------------------------------------------------
// Operation inputs / outputs
// ---------------------------------------------------------------------------

/// Input to `analyze_task`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeTaskInput {
    pub task: Task,
    /// Any context hints the controller wants to pass to the planner
    /// (e.g. repository URL, technology stack, relevant documentation paths).
    pub context: HashMap<String, String>,
}

/// Structured output from `analyze_task`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskAnalysis {
    /// High-level summary of the task from Kiro's perspective.
    pub summary: String,
    /// Ordered list of suggested implementation steps.
    pub suggested_steps: Vec<SuggestedStep>,
    /// Risks or unknowns identified by the planner.
    pub risks: Vec<String>,
    /// Raw CLI output (preserved for audit / debugging).
    pub raw_output: String,
}

/// A single suggested step within a task analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedStep {
    pub sequence: u32,
    pub title: String,
    pub description: String,
    /// Which agent should handle this step (`"kilo"`, `"opencode"`, …).
    pub assigned_agent: Option<String>,
    pub approval_required: bool,
}

/// Input to `create_acceptance_criteria`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptanceCriteriaInput {
    pub task: Task,
    /// Already-planned steps (if available) to make the criteria more precise.
    pub steps: Vec<Step>,
}

/// Output of `create_acceptance_criteria`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptanceCriteriaOutput {
    pub criteria: Vec<AcceptanceCriterion>,
    pub raw_output: String,
}

// ---------------------------------------------------------------------------
// Core adapter methods
// ---------------------------------------------------------------------------

impl KiroAdapter {
    // ------------------------------------------------------------------
    // analyze_task
    // ------------------------------------------------------------------

    /// Invoke `kiro-cli analyze` with the task details serialised as JSON and
    /// parse the structured response.
    ///
    /// CLI contract:
    ///   ```text
    ///   kiro-cli analyze --task-json '<json>' [--context-json '<json>']
    ///   ```text
    ///   Exit 0 on success; stdout is a JSON `TaskAnalysis` object.
    pub fn analyze_task(&self, input: &AnalyzeTaskInput) -> AdapterResult<TaskAnalysis> {
        let task_json =
            serde_json::to_string(&input.task).map_err(|e| AdapterError::Other(e.to_string()))?;

        let context_json = serde_json::to_string(&input.context)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let args = vec![
            "analyze",
            "--task-json",
            &task_json,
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

        // Try to deserialise the structured JSON output first.
        // Fall back to building a minimal TaskAnalysis from the raw text so
        // callers always get a usable result even with older CLI versions.
        let analysis = parse_task_analysis(&out.stdout, &self.cli_bin)?;
        Ok(analysis)
    }

    // ------------------------------------------------------------------
    // create_acceptance_criteria
    // ------------------------------------------------------------------

    /// Invoke `kiro-cli acceptance-criteria` and return a list of structured
    /// acceptance criteria for the given task.
    ///
    /// CLI contract:
    ///   ```text
    ///   kiro-cli acceptance-criteria --task-json '<json>' [--steps-json '<json>']
    ///   ```text
    ///   Exit 0 on success; stdout is a JSON `AcceptanceCriteriaOutput` object.
    pub fn create_acceptance_criteria(
        &self,
        input: &AcceptanceCriteriaInput,
    ) -> AdapterResult<AcceptanceCriteriaOutput> {
        let task_json =
            serde_json::to_string(&input.task).map_err(|e| AdapterError::Other(e.to_string()))?;

        let steps_json = serde_json::to_string(&input.steps)
            .map_err(|e| AdapterError::Other(e.to_string()))?;

        let args = vec![
            "acceptance-criteria",
            "--task-json",
            &task_json,
            "--steps-json",
            &steps_json,
            "--output-format",
            "json",
        ];

        let out = run_command(
            &self.cli_bin,
            &args,
            self.working_dir.as_deref(),
            Some(&self.extra_env),
        )?;

        let result = parse_acceptance_criteria(&out.stdout, &self.cli_bin)?;
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// Output parsers
// ---------------------------------------------------------------------------

/// Parse `kiro-cli analyze` output.
///
/// Attempts full JSON deserialisation; falls back to a plain-text wrapper so
/// callers never receive a parse error just because the CLI returned
/// unstructured prose.
fn parse_task_analysis(raw: &str, cmd: &str) -> AdapterResult<TaskAnalysis> {
    // Try structured JSON first.
    if let Ok(analysis) = serde_json::from_str::<TaskAnalysis>(raw) {
        return Ok(analysis);
    }

    // Try a partial parse: maybe the CLI wraps the real payload.
    #[derive(Deserialize)]
    struct Envelope {
        data: Option<TaskAnalysis>,
        result: Option<TaskAnalysis>,
    }
    if let Ok(env) = serde_json::from_str::<Envelope>(raw) {
        if let Some(a) = env.data.or(env.result) {
            return Ok(a);
        }
    }

    // If the output is not JSON at all, wrap it in a minimal TaskAnalysis so
    // the caller can still see the raw text.
    if raw.trim().is_empty() {
        return Err(AdapterError::ParseError {
            cmd: cmd.to_string(),
            reason: "empty output from kiro-cli analyze".to_string(),
        });
    }

    Ok(TaskAnalysis {
        summary: raw.lines().next().unwrap_or("").to_string(),
        suggested_steps: Vec::new(),
        risks: Vec::new(),
        raw_output: raw.to_string(),
    })
}

/// Parse `kiro-cli acceptance-criteria` output.
fn parse_acceptance_criteria(raw: &str, cmd: &str) -> AdapterResult<AcceptanceCriteriaOutput> {
    // Try full JSON first.
    if let Ok(out) = serde_json::from_str::<AcceptanceCriteriaOutput>(raw) {
        return Ok(out);
    }

    // Try a flat array of criteria.
    if let Ok(criteria) = serde_json::from_str::<Vec<AcceptanceCriterion>>(raw) {
        return Ok(AcceptanceCriteriaOutput {
            criteria,
            raw_output: raw.to_string(),
        });
    }

    if raw.trim().is_empty() {
        return Err(AdapterError::ParseError {
            cmd: cmd.to_string(),
            reason: "empty output from kiro-cli acceptance-criteria".to_string(),
        });
    }

    // Plain-text fallback: treat each non-empty line as one criterion.
    let criteria = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| AcceptanceCriterion {
            id: format!("AC-{:02}", i + 1),
            description: line.trim().to_string(),
            mandatory: true,
        })
        .collect();

    Ok(AcceptanceCriteriaOutput {
        criteria,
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
    fn parse_task_analysis_full_json() {
        let json = serde_json::json!({
            "summary": "Build the feature",
            "suggested_steps": [
                {
                    "sequence": 1,
                    "title": "Write tests",
                    "description": "TDD first",
                    "assigned_agent": "kilo",
                    "approval_required": false
                }
            ],
            "risks": ["Scope creep"],
            "raw_output": ""
        });
        let result = parse_task_analysis(&json.to_string(), "kiro-cli").unwrap();
        assert_eq!(result.summary, "Build the feature");
        assert_eq!(result.suggested_steps.len(), 1);
        assert_eq!(result.risks, vec!["Scope creep"]);
    }

    #[test]
    fn parse_task_analysis_plain_text_fallback() {
        let text = "This is a plain text analysis\nWith multiple lines";
        let result = parse_task_analysis(text, "kiro-cli").unwrap();
        assert_eq!(result.summary, "This is a plain text analysis");
        assert!(result.suggested_steps.is_empty());
        assert_eq!(result.raw_output, text);
    }

    #[test]
    fn parse_task_analysis_empty_is_error() {
        let result = parse_task_analysis("", "kiro-cli");
        assert!(result.is_err());
    }

    #[test]
    fn parse_acceptance_criteria_json_array() {
        let json = serde_json::json!([
            {"id": "AC-01", "description": "Must compile", "mandatory": true},
            {"id": "AC-02", "description": "Tests must pass", "mandatory": true}
        ]);
        let result = parse_acceptance_criteria(&json.to_string(), "kiro-cli").unwrap();
        assert_eq!(result.criteria.len(), 2);
        assert_eq!(result.criteria[0].id, "AC-01");
    }

    #[test]
    fn parse_acceptance_criteria_plain_text_fallback() {
        let text = "Feature works end-to-end\nNo regressions introduced";
        let result = parse_acceptance_criteria(text, "kiro-cli").unwrap();
        assert_eq!(result.criteria.len(), 2);
        assert_eq!(result.criteria[0].id, "AC-01");
        assert_eq!(
            result.criteria[0].description,
            "Feature works end-to-end"
        );
    }
}
