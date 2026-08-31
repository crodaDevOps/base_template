// Agent adapter modules for the ai-flow workflow controller.
//
// Each adapter wraps an external CLI tool and exposes a typed Rust interface:
//   - KiroAdapter  → `kiro-cli`   (planner, read-only)
//   - KiloAdapter  → `kilocode`   (builder, write-access)
//   - OpenCodeAdapter → `opencode` (reviewer, read-only)

pub mod kiro;
pub mod kilo;
pub mod opencode;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Shared error type
// ---------------------------------------------------------------------------

/// Errors that can occur when invoking an agent adapter.
#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    /// The external CLI binary could not be launched.
    #[error("Failed to launch CLI `{cmd}`: {source}")]
    LaunchFailed {
        cmd: String,
        #[source]
        source: std::io::Error,
    },

    /// The CLI exited with a non-zero status code.
    #[error("CLI `{cmd}` exited with status {code}:\n{stderr}")]
    NonZeroExit {
        cmd: String,
        code: i32,
        stderr: String,
    },

    /// The CLI output could not be parsed as expected.
    #[error("Failed to parse output from `{cmd}`: {reason}")]
    ParseError { cmd: String, reason: String },

    /// A working-directory or path operation failed.
    #[error("I/O error in adapter: {0}")]
    Io(#[from] std::io::Error),

    /// Any other error.
    #[error("{0}")]
    Other(String),
}

pub type AdapterResult<T> = std::result::Result<T, AdapterError>;

// ---------------------------------------------------------------------------
// Shared helper – run a command and collect stdout/stderr
// ---------------------------------------------------------------------------

/// Outcome of running an external command.
#[derive(Debug)]
#[allow(dead_code)] // stderr and exit_code are available for callers / debugging
pub(crate) struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Execute `program` with `args`, optionally in `working_dir`, and return the
/// captured output.  Returns `Err(AdapterError::LaunchFailed)` if the process
/// could not be spawned at all, or `Err(AdapterError::NonZeroExit)` if the
/// process exits with a non-zero status.
pub(crate) fn run_command(
    program: &str,
    args: &[&str],
    working_dir: Option<&str>,
    env: Option<&HashMap<String, String>>,
) -> AdapterResult<CommandOutput> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);

    if let Some(dir) = working_dir {
        cmd.current_dir(dir);
    }

    if let Some(vars) = env {
        for (k, v) in vars {
            cmd.env(k, v);
        }
    }

    let output = cmd.output().map_err(|e| AdapterError::LaunchFailed {
        cmd: program.to_string(),
        source: e,
    })?;

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let exit_code = output.status.code().unwrap_or(-1);

    if !output.status.success() {
        return Err(AdapterError::NonZeroExit {
            cmd: program.to_string(),
            code: exit_code,
            stderr,
        });
    }

    Ok(CommandOutput {
        stdout,
        stderr,
        exit_code,
    })
}

// ---------------------------------------------------------------------------
// Common result payloads shared across adapters
// ---------------------------------------------------------------------------

/// A single acceptance-criterion item produced by Kiro.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptanceCriterion {
    /// Human-readable description of what must be true.
    pub description: String,
    /// Machine-friendly identifier (e.g. "AC-01").
    pub id: String,
    /// Whether the criterion is mandatory (`true`) or optional (`false`).
    pub mandatory: bool,
}

/// Structured output from a validation run (OpenCode reviewer).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationResult {
    pub passed: bool,
    pub issues: Vec<ValidationIssue>,
    pub summary: String,
}

/// A single issue reported during validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub severity: IssueSeverity,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Error,
    Warning,
    Info,
}

/// Structured output from a test run (OpenCode reviewer).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestResult {
    pub passed: bool,
    pub total: u32,
    pub failed: u32,
    pub skipped: u32,
    pub output: String,
}
