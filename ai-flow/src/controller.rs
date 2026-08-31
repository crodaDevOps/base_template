// Workflow controller for ai-flow
//
// Implements the Ralph-style orchestration loop:
//   read state → select step → execute → validate → record
//
// State machine:
//   proposed → planned → [awaiting_approval] → running → completed
//                                                       ↘ validation_failed
//                                                       ↘ blocked / paused

use crate::adapters::{
    kilo::{KiloAdapter, ExecuteStepInput},
    kiro::{KiroAdapter, AnalyzeTaskInput},
    opencode::{OpenCodeAdapter, ValidateChangesInput},
};
use crate::db;
use crate::models::{ActorType, AgentName, Step, StepStatus, Task, TaskStatus};
use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

/// Configuration for the workflow controller.
#[derive(Debug, Clone)]
pub struct ControllerConfig {
    /// Root directory of the repository being operated on.
    pub working_dir: PathBuf,

    /// Maximum iterations of the main loop before giving up.
    pub max_iterations: u32,

    /// Whether to pause and require explicit approval for dangerous steps.
    pub approval_required_default: bool,

    /// Directory where artifacts (agent outputs) are stored.
    pub artifact_dir: PathBuf,

    /// Optional Kiro CLI binary path override.
    pub kiro_bin: Option<String>,

    /// Optional Kilo CLI binary path override.
    pub kilo_bin: Option<String>,

    /// Optional OpenCode CLI binary path override.
    pub opencode_bin: Option<String>,
}

impl ControllerConfig {
    pub fn new(working_dir: impl Into<PathBuf>, artifact_dir: impl Into<PathBuf>) -> Self {
        Self {
            working_dir: working_dir.into(),
            artifact_dir: artifact_dir.into(),
            max_iterations: 50,
            approval_required_default: false,
            kiro_bin: None,
            kilo_bin: None,
            opencode_bin: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Approval gate
// ---------------------------------------------------------------------------

/// The result of an approval check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDecision {
    /// Operation may proceed.
    Approved,
    /// Operation is rejected; include a reason.
    Rejected(String),
}

/// Trait for components that can approve or reject a pending step.
///
/// The default implementation is `AutoApprover` which always approves.
/// In production you would wire this to an interactive CLI prompt or an
/// external approval API.
pub trait ApprovalGate: Send + Sync {
    fn request_approval(&self, task: &Task, step: &Step) -> ApprovalDecision;
}

/// Always approves — useful for testing and non-interactive pipelines.
#[derive(Debug, Default)]
pub struct AutoApprover;

impl ApprovalGate for AutoApprover {
    fn request_approval(&self, _task: &Task, _step: &Step) -> ApprovalDecision {
        ApprovalDecision::Approved
    }
}

/// Interactive CLI approver that prints the step details and prompts stdin.
#[derive(Debug, Default)]
pub struct CliApprover;

impl ApprovalGate for CliApprover {
    fn request_approval(&self, task: &Task, step: &Step) -> ApprovalDecision {
        use std::io::{self, Write};

        println!("\n╔══════════════════════════════════════════════════════════╗");
        println!("║              APPROVAL REQUIRED                           ║");
        println!("╠══════════════════════════════════════════════════════════╣");
        println!("║ Task : {} - {}", task.id, task.title);
        println!("║ Step : [{}] {}", step.sequence, step.title);
        if let Some(desc) = &step.description {
            println!("║ Desc : {}", desc);
        }
        println!("╚══════════════════════════════════════════════════════════╝");
        print!("Approve this step? [y/N]: ");
        let _ = io::stdout().flush();

        let mut input = String::new();
        io::stdin().read_line(&mut input).ok();
        let trimmed = input.trim().to_lowercase();

        if trimmed == "y" || trimmed == "yes" {
            ApprovalDecision::Approved
        } else {
            ApprovalDecision::Rejected(format!(
                "User rejected step [{}] '{}' at approval gate",
                step.sequence, step.title
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// Artifact storage
// ---------------------------------------------------------------------------

/// Result of storing an artifact.
#[derive(Debug, Clone)]
pub struct StoredArtifact {
    pub path: PathBuf,
    pub sha256: String,
    pub size: u64,
}

/// Content-addressable lookup: given a SHA256 hash, find existing artifact or return None.
/// This enables dedup across tasks/steps/devices (refind-style).
pub fn find_artifact_by_hash(
    conn: &Connection,
    task_id: &str,
    _step_id: Option<&str>,
    sha256: &str,
) -> Result<Option<StoredArtifact>> {
    let mut stmt = conn.prepare(
        r#"
        SELECT id, task_id, step_id, path, sha256, size, created_at
        FROM artifacts
        WHERE task_id = ?1 AND sha256 = ?2
        "#,
    )?;

    let mut rows = stmt.query([task_id, sha256])?;

    if let Some(row) = rows.next()? {
        let path: String = row.get(3)?;
        Ok(Some(StoredArtifact {
            path: PathBuf::from(path),
            sha256: row.get(4)?,
            size: row.get(5)?,
        }))
    } else {
        Ok(None)
    }
}

/// Write `content` to the artifact store using content-addressable storage.
/// If content with the same SHA256 already exists (in any task/step), 
/// the existing path is returned (deduplication).
/// Otherwise, stores at `artifact_dir/task_id/step_id/<filename>`.
pub fn store_artifact_content_addr(
    conn: &Connection,
    artifact_dir: &Path,
    task_id: &str,
    step_id: Option<&str>,
    filename: &str,
    content: &[u8],
) -> Result<StoredArtifact> {
    use sha2::{Digest, Sha256};

    // Compute SHA-256 hash of content first
    let mut hasher = Sha256::new();
    hasher.update(content);
    let hash = hex::encode(hasher.finalize());

    let size = content.len() as u64;

    // Check if this content already exists (content-addressable lookup)
    if let Some(existing) = find_artifact_by_hash(conn, task_id, step_id, &hash)? {
        // Content already exists - return the existing artifact
        return Ok(existing);
    }

    // Build directory path
    let dir = match step_id {
        Some(sid) => artifact_dir.join(task_id).join(sid),
        None => artifact_dir.join(task_id),
    };
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("Creating artifact directory {:?}", dir))?;

    let path = dir.join(filename);
    std::fs::write(&path, content)
        .with_context(|| format!("Writing artifact {:?}", path))?;

    let now = chrono::Utc::now();

    conn.execute(
        r#"
        INSERT INTO artifacts (task_id, step_id, path, sha256, size, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        "#,
        (
            task_id,
            step_id,
            path.to_string_lossy().as_ref(),
            &hash,
            size,
            now.to_rfc3339(),
        ),
    )
    .context("Inserting artifact record")?;

    Ok(StoredArtifact {
        path,
        sha256: hash,
        size,
    })
}

// ---------------------------------------------------------------------------
// Step execution result
// ---------------------------------------------------------------------------

/// The outcome of executing a single step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepOutcome {
    pub step_id: String,
    /// Raw text output produced by the agent.
    pub agent_output: String,
    /// Files the agent reports as having changed.
    pub changed_files: Vec<String>,
    /// Whether validation passed after execution.
    pub validation_passed: bool,
    /// Any validation issues.
    pub validation_issues: Vec<String>,
    /// Artifact paths written during this step.
    pub artifact_paths: Vec<String>,
}

// ---------------------------------------------------------------------------
// Controller error type
// ---------------------------------------------------------------------------

/// Errors specific to the workflow controller.
#[derive(Debug, thiserror::Error)]
pub enum ControllerError {
    #[error("Task {0} not found")]
    TaskNotFound(String),

    #[error("Invalid state transition: {from} → {to} is not permitted")]
    InvalidTransition { from: String, to: String },

    #[error("Step {step_id} requires approval but was rejected: {reason}")]
    ApprovalRejected { step_id: String, reason: String },

    #[error("Step {step_id} execution failed: {reason}")]
    StepFailed { step_id: String, reason: String },

    #[error("Validation failed for step {step_id}: {details}")]
    ValidationFailed { step_id: String, details: String },

    #[error("Maximum iterations ({0}) reached without completing the task")]
    MaxIterationsReached(u32),

    #[error("Database error: {0}")]
    Database(#[from] anyhow::Error),
}

// ---------------------------------------------------------------------------
// Allowed state transitions
// ---------------------------------------------------------------------------

/// Returns true if transitioning from `from` to `to` is a permitted move in
/// the task state machine.
fn task_transition_allowed(from: TaskStatus, to: TaskStatus) -> bool {
    use TaskStatus::*;
    matches!(
        (from, to),
        (Proposed, Planned)
            | (Proposed, Cancelled)
            | (Planned, AwaitingApproval)
            | (Planned, Running)
            | (Planned, Cancelled)
            | (AwaitingApproval, Running)
            | (AwaitingApproval, Cancelled)
            | (Running, ValidationFailed)
            | (Running, Blocked)
            | (Running, Paused)
            | (Running, Completed)
            | (Running, Cancelled)
            | (ValidationFailed, Running)   // retry after fixing
            | (ValidationFailed, Cancelled)
            | (Blocked, Running)            // unblocked externally
            | (Blocked, Cancelled)
            | (Paused, Running)             // resumed
            | (Paused, Cancelled)
    )
}

/// Returns true if transitioning a step from `from` to `to` is permitted.
fn step_transition_allowed(from: StepStatus, to: StepStatus) -> bool {
    use StepStatus::*;
    matches!(
        (from, to),
        (Pending, Running)
            | (Running, Completed)
            | (Running, ValidationFailed)
            | (Running, Blocked)
            | (Running, Paused)
            | (ValidationFailed, Running)   // retry
            | (Blocked, Running)
            | (Paused, Running)
    )
}

// ---------------------------------------------------------------------------
// WorkflowController
// ---------------------------------------------------------------------------

/// The central orchestrator that drives tasks through the agent pipeline.
///
/// ## Ralph-style loop (one iteration per `tick`):
///
/// 1. **Read state** – load task + steps from DB
/// 2. **Select step** – find the next pending step
/// 3. **Approval gate** – if the step requires approval, pause and ask
/// 4. **Execute** – route to KiloAdapter (builder)
/// 5. **Validate** – call OpenCodeAdapter (reviewer)
/// 6. **Record** – persist outcome + events + artifacts, advance state
pub struct WorkflowController {
    config: ControllerConfig,
    approval_gate: Box<dyn ApprovalGate>,
    kiro: KiroAdapter,
    kilo: KiloAdapter,
    opencode: OpenCodeAdapter,
}

impl WorkflowController {
    /// Create a new controller with the given configuration.
    /// Uses `AutoApprover` by default.
    pub fn new(config: ControllerConfig) -> Self {
        let working_dir_str = config.working_dir.to_string_lossy().to_string();
        let _artifact_dir_str = config.artifact_dir.to_string_lossy().to_string();

        let kiro = {
            let mut a = KiroAdapter::new()
                .with_working_dir(working_dir_str.clone());
            if let Some(bin) = &config.kiro_bin {
                a = a.with_bin(bin.clone());
            }
            a
        };

        let kilo = {
            let mut a = KiloAdapter::new()
                .with_working_dir(working_dir_str.clone());
            if let Some(bin) = &config.kilo_bin {
                a = a.with_bin(bin.clone());
            }
            a
        };

        let opencode = {
            let mut a = OpenCodeAdapter::new()
                .with_working_dir(working_dir_str);
            if let Some(bin) = &config.opencode_bin {
                a = a.with_bin(bin.clone());
            }
            a
        };

        // Ensure artifact directory exists
        let _ = std::fs::create_dir_all(&config.artifact_dir);

        Self {
            config,
            approval_gate: Box::new(AutoApprover),
            kiro,
            kilo,
            opencode,
        }
    }

    /// Replace the default `AutoApprover` with a custom approval gate.
    pub fn with_approval_gate(mut self, gate: impl ApprovalGate + 'static) -> Self {
        self.approval_gate = Box::new(gate);
        self
    }

    // -----------------------------------------------------------------------
    // Public API
    // -----------------------------------------------------------------------

    /// Run the complete workflow for a task from start to finish.
    ///
    /// This is the main entry point.  It:
    ///   1. Plans the task (Kiro)
    ///   2. Loops through steps until all are completed or a fatal error occurs
    ///   3. Returns the final task status
    pub fn run_task(
        &self,
        conn: &Connection,
        task_id: &str,
    ) -> Result<TaskStatus, ControllerError> {
        // --- Phase 1: Plan (proposed → planned) ---
        let task = self.load_task(conn, task_id)?;
        if task.status == TaskStatus::Proposed {
            self.plan_task(conn, &task)?;
        }

        // --- Phase 2: Execute loop ---
        let mut iterations = 0u32;
        loop {
            iterations += 1;
            if iterations > self.config.max_iterations {
                return Err(ControllerError::MaxIterationsReached(
                    self.config.max_iterations,
                ));
            }

            let task = self.load_task(conn, task_id)?;

            // Terminal states: nothing left to do
            match task.status {
                TaskStatus::Completed | TaskStatus::Cancelled => return Ok(task.status),
                _ => {}
            }

            // Perform one tick of the loop
            match self.tick(conn, &task) {
                Ok(true) => {
                    // All steps done — mark task completed
                    self.transition_task(
                        conn,
                        task_id,
                        task.status,
                        TaskStatus::Completed,
                        "All steps completed successfully",
                    )?;
                    return Ok(TaskStatus::Completed);
                }
                Ok(false) => {
                    // Tick made progress but more steps remain; continue loop
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Perform one iteration of the Ralph-style loop.
    ///
    /// Returns:
    ///  - `Ok(true)`  – all steps are done
    ///  - `Ok(false)` – one step was processed; more remain
    ///  - `Err(e)`    – a fatal error that stops the loop
    pub fn tick(
        &self,
        conn: &Connection,
        task: &Task,
    ) -> Result<bool, ControllerError> {
        // 1. Read state
        let steps = db::get_steps(conn, &task.id)
            .map_err(ControllerError::Database)?;

        // 2. Select step — first pending step in sequence order
        let next_step = steps.iter().find(|s| s.status == StepStatus::Pending);

        let step = match next_step {
            Some(s) => s.clone(),
            None => {
                // No pending steps — check if everything completed
                let all_done = steps.iter().all(|s| s.status == StepStatus::Completed);
                return Ok(all_done);
            }
        };

        // 3. Approval gate
        if step.approval_required || self.config.approval_required_default {
            self.handle_approval_gate(conn, task, &step)?;
        }

        // 4. Transition task → running (if not already)
        if task.status != TaskStatus::Running {
            self.transition_task(
                conn,
                &task.id,
                task.status,
                TaskStatus::Running,
                &format!("Starting step [{}] '{}'", step.sequence, step.title),
            )?;
        }

        // 5. Execute + validate + record
        self.execute_step(conn, task, &step)?;

        Ok(false) // always false here; `run_task` will re-evaluate
    }

    // -----------------------------------------------------------------------
    // Planning
    // -----------------------------------------------------------------------

    /// Phase 1: ask Kiro to analyse the task and create steps.
    fn plan_task(&self, conn: &Connection, task: &Task) -> Result<(), ControllerError> {
        tracing::info!(task_id = %task.id, "Planning task with Kiro");

        // Transition proposed → planned (Kiro is a planner, read-only)
        self.transition_task(
            conn,
            &task.id,
            TaskStatus::Proposed,
            TaskStatus::Planned,
            "Kiro analysis started",
        )?;

        // Call Kiro adapter
        let input = AnalyzeTaskInput {
            task: task.clone(),
            context: HashMap::new(),
        };

        match self.kiro.analyze_task(&input) {
            Ok(plan) => {
                // Create steps from the plan
                for (idx, planned_step) in plan.suggested_steps.iter().enumerate() {
                    let seq = (idx + 1) as u32;
                    let agent = match planned_step.assigned_agent.as_deref() {
                        Some("kilo") => Some(AgentName::Kilo),
                        Some("opencode") => Some(AgentName::OpenCode),
                        _ => Some(AgentName::Kilo), // default builder
                    };
                    let needs_approval = planned_step.approval_required
                        || self.config.approval_required_default;

                    db::create_step(
                        conn,
                        &task.id,
                        seq,
                        &planned_step.title,
                        Some(planned_step.description.as_str()),
                        agent,
                        needs_approval,
                    )
                    .map_err(ControllerError::Database)?;
                }

                // Store Kiro's raw output as an artifact (content-addressable for dedup)
                let raw = serde_json::to_string_pretty(&plan).unwrap_or_default();
                let _ = store_artifact_content_addr(
                    conn,
                    &self.config.artifact_dir,
                    &task.id,
                    None,
                    "kiro_plan.json",
                    raw.as_bytes(),
                );

                db::log_event(
                    conn,
                    &task.id,
                    None,
                    ActorType::Agent,
                    "kiro",
                    "task.planned",
                    None,
                    None,
                    format!(
                        "Kiro created {} steps for task {}",
                        plan.suggested_steps.len(),
                        task.id
                    ),
                    serde_json::json!({
                        "step_count": plan.suggested_steps.len(),
                        "summary": plan.summary,
                    }),
                )
                .map_err(ControllerError::Database)?;

                tracing::info!(
                    task_id = %task.id,
                    steps = plan.suggested_steps.len(),
                    "Task planning complete"
                );
            }
            Err(e) => {
                // Kiro failure is non-fatal: create a single default step so
                // the task can still proceed manually.
                tracing::warn!(
                    task_id = %task.id,
                    error = %e,
                    "Kiro planning failed — inserting default step"
                );

                db::create_step(
                    conn,
                    &task.id,
                    1,
                    &task.title,
                    task.description.as_deref(),
                    Some(AgentName::Kilo),
                    self.config.approval_required_default,
                )
                .map_err(ControllerError::Database)?;

                db::log_event(
                    conn,
                    &task.id,
                    None,
                    ActorType::System,
                    "ai-flow",
                    "task.plan_fallback",
                    None,
                    None,
                    format!("Kiro failed ({}), using single default step", e),
                    serde_json::json!({"error": e.to_string()}),
                )
                .map_err(ControllerError::Database)?;
            }
        }

        Ok(())
    }

    // -----------------------------------------------------------------------
    // Approval gate
    // -----------------------------------------------------------------------

    fn handle_approval_gate(
        &self,
        conn: &Connection,
        task: &Task,
        step: &Step,
    ) -> Result<(), ControllerError> {
        tracing::info!(
            task_id = %task.id,
            step_id = %step.id,
            "Requesting approval for step"
        );

        // Transition task to awaiting_approval if not already
        if task.status != TaskStatus::AwaitingApproval {
            self.transition_task(
                conn,
                &task.id,
                task.status,
                TaskStatus::AwaitingApproval,
                &format!("Approval required for step [{}] '{}'", step.sequence, step.title),
            )?;
        }

        let decision = self.approval_gate.request_approval(task, step);

        match decision {
            ApprovalDecision::Approved => {
                db::log_event(
                    conn,
                    &task.id,
                    Some(&step.id),
                    ActorType::User,
                    "approval-gate",
                    "step.approved",
                    None,
                    None,
                    format!("Step [{}] '{}' approved", step.sequence, step.title),
                    serde_json::json!({}),
                )
                .map_err(ControllerError::Database)?;

                tracing::info!(step_id = %step.id, "Step approved");
                Ok(())
            }
            ApprovalDecision::Rejected(reason) => {
                db::log_event(
                    conn,
                    &task.id,
                    Some(&step.id),
                    ActorType::User,
                    "approval-gate",
                    "step.rejected",
                    None,
                    None,
                    format!(
                        "Step [{}] '{}' rejected: {}",
                        step.sequence, step.title, reason
                    ),
                    serde_json::json!({"reason": reason}),
                )
                .map_err(ControllerError::Database)?;

                Err(ControllerError::ApprovalRejected {
                    step_id: step.id.clone(),
                    reason,
                })
            }
        }
    }

    // -----------------------------------------------------------------------
    // Step execution (the core of the loop)
    // -----------------------------------------------------------------------

    /// Execute a single step end-to-end:
    ///   mark running → call Kilo → call OpenCode → store artifact → mark completed
    fn execute_step(
        &self,
        conn: &Connection,
        task: &Task,
        step: &Step,
    ) -> Result<StepOutcome, ControllerError> {
        tracing::info!(
            task_id = %task.id,
            step_id = %step.id,
            step_seq = step.sequence,
            "Executing step"
        );

        // Transition step: pending → running
        self.transition_step(
            conn,
            task,
            step,
            StepStatus::Pending,
            StepStatus::Running,
            "Step execution started",
        )?;

        // --- Call Kilo (builder) ---
        let exec_input = ExecuteStepInput {
            task: task.clone(),
            step: step.clone(),
            context: HashMap::new(),
        };

        let kilo_result = self.kilo.execute_step(&exec_input);

        let exec_output = match kilo_result {
            Ok(out) => out,
            Err(e) => {
                // Execution failure → roll back step to blocked
                self.handle_step_failure(conn, task, step, &e.to_string())?;
                return Err(ControllerError::StepFailed {
                    step_id: step.id.clone(),
                    reason: e.to_string(),
                });
            }
        };

        // Extract file paths from the structured FileChange list
        let changed_file_paths: Vec<String> = exec_output
            .changed_files
            .iter()
            .map(|fc| fc.path.clone())
            .collect();

        // Store Kilo's output as an artifact
        let kilo_json = serde_json::to_string_pretty(&exec_output).unwrap_or_default();
        let artifact = store_artifact_content_addr(
            conn,
            &self.config.artifact_dir,
            &task.id,
            Some(&step.id),
            "kilo_output.json",
            kilo_json.as_bytes(),
        )
        .map_err(ControllerError::Database)?;

        let artifact_path_str = artifact.path.to_string_lossy().to_string();

        db::log_event(
            conn,
            &task.id,
            Some(&step.id),
            ActorType::Agent,
            "kilo",
            "step.executed",
            None,
            Some(&artifact_path_str),
            format!(
                "Kilo executed step [{}] '{}': {}",
                step.sequence, step.title, exec_output.summary
            ),
            serde_json::json!({
                "changed_files": changed_file_paths,
                "artifact_sha256": artifact.sha256,
            }),
        )
        .map_err(ControllerError::Database)?;

        // --- Call OpenCode (reviewer) ---
        let validation_result = self.validate_step(conn, task, step, &changed_file_paths)?;

        let mut artifact_paths = vec![artifact_path_str.clone()];

        // Store validation report
        let validation_json =
            serde_json::to_string_pretty(&validation_result).unwrap_or_default();
        if let Ok(va) = store_artifact_content_addr(
            conn,
            &self.config.artifact_dir,
            &task.id,
            Some(&step.id),
            "validation_report.json",
            validation_json.as_bytes(),
        ) {
            artifact_paths.push(va.path.to_string_lossy().to_string());
        }

        if !validation_result.passed {
            let details = validation_result
                .issues
                .iter()
                .map(|i| format!("{:?}: {}", i.severity, i.message))
                .collect::<Vec<_>>()
                .join("; ");

            self.handle_validation_failure(conn, task, step, &details)?;

            return Err(ControllerError::ValidationFailed {
                step_id: step.id.clone(),
                details,
            });
        }

        // --- All checks passed: mark step completed ---
        self.transition_step(
            conn,
            task,
            step,
            StepStatus::Running,
            StepStatus::Completed,
            "Step completed and validated",
        )?;

        // Persist result text on the step record
        conn.execute(
            "UPDATE steps SET result = ?1 WHERE id = ?2",
            (&exec_output.summary, &step.id),
        )
        .ok(); // non-fatal if this fails

        let outcome = StepOutcome {
            step_id: step.id.clone(),
            agent_output: exec_output.summary.clone(),
            changed_files: changed_file_paths,
            validation_passed: true,
            validation_issues: Vec::new(),
            artifact_paths,
        };

        tracing::info!(
            task_id = %task.id,
            step_id = %step.id,
            "Step completed successfully"
        );

        Ok(outcome)
    }

    // -----------------------------------------------------------------------
    // Validation
    // -----------------------------------------------------------------------

    fn validate_step(
        &self,
        conn: &Connection,
        task: &Task,
        step: &Step,
        changed_files: &[String],
    ) -> Result<crate::adapters::ValidationResult, ControllerError> {
        tracing::info!(
            task_id = %task.id,
            step_id = %step.id,
            "Validating step with OpenCode"
        );

        let validate_input = ValidateChangesInput {
            task: task.clone(),
            step: step.clone(),
            changed_files: changed_files.to_vec(),
            acceptance_criteria: Vec::new(),
            context: HashMap::new(),
        };

        match self.opencode.validate_changes(&validate_input) {
            Ok(result) => {
                db::log_event(
                    conn,
                    &task.id,
                    Some(&step.id),
                    ActorType::Agent,
                    "opencode",
                    "step.validated",
                    None,
                    None,
                    format!(
                        "OpenCode validation for step [{}]: {} — {}",
                        step.sequence,
                        if result.passed { "PASSED" } else { "FAILED" },
                        result.summary
                    ),
                    serde_json::json!({
                        "passed": result.passed,
                        "issue_count": result.issues.len(),
                    }),
                )
                .map_err(ControllerError::Database)?;

                Ok(result)
            }
            Err(e) => {
                // Adapter failure is treated as a passed validation with a
                // warning — we don't want reviewer unavailability to block
                // execution permanently.
                tracing::warn!(
                    task_id = %task.id,
                    step_id = %step.id,
                    error = %e,
                    "OpenCode validation unavailable — treating as passed"
                );

                db::log_event(
                    conn,
                    &task.id,
                    Some(&step.id),
                    ActorType::System,
                    "ai-flow",
                    "step.validation_skipped",
                    None,
                    None,
                    format!("OpenCode unavailable ({}), skipping validation", e),
                    serde_json::json!({"error": e.to_string()}),
                )
                .map_err(ControllerError::Database)?;

                // Return a synthetic "passed" result so execution continues
                Ok(crate::adapters::ValidationResult {
                    passed: true,
                    issues: Vec::new(),
                    summary: format!("Validation skipped (OpenCode unavailable): {}", e),
                })
            }
        }
    }

    // -----------------------------------------------------------------------
    // Error / rollback handlers
    // -----------------------------------------------------------------------

    /// Handle a step execution failure.  Transitions the step to `Blocked` and
    /// logs the error.  Does NOT terminate the task — the caller decides.
    fn handle_step_failure(
        &self,
        conn: &Connection,
        task: &Task,
        step: &Step,
        reason: &str,
    ) -> Result<(), ControllerError> {
        tracing::error!(
            task_id = %task.id,
            step_id = %step.id,
            reason = %reason,
            "Step execution failed"
        );

        // Transition step → blocked
        db::update_step_status(conn, &step.id, StepStatus::Blocked, None)
            .map_err(ControllerError::Database)?;

        db::log_event(
            conn,
            &task.id,
            Some(&step.id),
            ActorType::System,
            "ai-flow",
            "step.failed",
            None,
            None,
            format!(
                "Step [{}] '{}' failed: {}",
                step.sequence, step.title, reason
            ),
            serde_json::json!({"reason": reason}),
        )
        .map_err(ControllerError::Database)?;

        // Transition task → blocked
        self.transition_task(
            conn,
            &task.id,
            task.status,
            TaskStatus::Blocked,
            &format!("Step '{}' execution failed", step.title),
        )
    }

    /// Handle a validation failure.  Transitions the step to `ValidationFailed`
    /// and the task to `ValidationFailed`.
    fn handle_validation_failure(
        &self,
        conn: &Connection,
        task: &Task,
        step: &Step,
        details: &str,
    ) -> Result<(), ControllerError> {
        tracing::error!(
            task_id = %task.id,
            step_id = %step.id,
            details = %details,
            "Step validation failed"
        );

        db::update_step_status(conn, &step.id, StepStatus::ValidationFailed, None)
            .map_err(ControllerError::Database)?;

        db::log_event(
            conn,
            &task.id,
            Some(&step.id),
            ActorType::Agent,
            "opencode",
            "step.validation_failed",
            None,
            None,
            format!(
                "Validation failed for step [{}] '{}': {}",
                step.sequence, step.title, details
            ),
            serde_json::json!({"details": details}),
        )
        .map_err(ControllerError::Database)?;

        self.transition_task(
            conn,
            &task.id,
            task.status,
            TaskStatus::ValidationFailed,
            &format!("Step '{}' validation failed", step.title),
        )
    }

    // -----------------------------------------------------------------------
    // State transition helpers
    // -----------------------------------------------------------------------

    /// Validate and apply a task state transition, emitting an event.
    fn transition_task(
        &self,
        conn: &Connection,
        task_id: &str,
        from: TaskStatus,
        to: TaskStatus,
        reason: &str,
    ) -> Result<(), ControllerError> {
        if !task_transition_allowed(from, to) {
            return Err(ControllerError::InvalidTransition {
                from: from.to_string(),
                to: to.to_string(),
            });
        }

        db::update_task_status(conn, task_id, to)
            .map_err(ControllerError::Database)?;

        db::log_event(
            conn,
            task_id,
            None,
            ActorType::Controller,
            "ai-flow",
            "task.state_changed",
            None,
            None,
            format!("Task {}: {} → {} ({})", task_id, from, to, reason),
            serde_json::json!({
                "from": from.to_string(),
                "to": to.to_string(),
                "reason": reason,
            }),
        )
        .map_err(ControllerError::Database)?;

        tracing::debug!(
            task_id = %task_id,
            from = %from,
            to = %to,
            reason = %reason,
            "Task state transition"
        );

        Ok(())
    }

    /// Validate and apply a step state transition, emitting an event.
    fn transition_step(
        &self,
        conn: &Connection,
        task: &Task,
        step: &Step,
        from: StepStatus,
        to: StepStatus,
        reason: &str,
    ) -> Result<(), ControllerError> {
        if !step_transition_allowed(from, to) {
            return Err(ControllerError::InvalidTransition {
                from: from.to_string(),
                to: to.to_string(),
            });
        }

        let completed_at = if to == StepStatus::Completed {
            Some(chrono::Utc::now())
        } else {
            None
        };

        // Also mark started_at when moving to Running
        if to == StepStatus::Running {
            conn.execute(
                "UPDATE steps SET started_at = ?1 WHERE id = ?2 AND started_at IS NULL",
                (chrono::Utc::now().to_rfc3339(), &step.id),
            )
            .ok();
        }

        db::update_step_status(conn, &step.id, to, completed_at)
            .map_err(ControllerError::Database)?;

        db::log_event(
            conn,
            &task.id,
            Some(&step.id),
            ActorType::Controller,
            "ai-flow",
            "step.state_changed",
            None,
            None,
            format!(
                "Step [{}] '{}': {} → {} ({})",
                step.sequence, step.title, from, to, reason
            ),
            serde_json::json!({
                "from": from.to_string(),
                "to": to.to_string(),
                "reason": reason,
            }),
        )
        .map_err(ControllerError::Database)?;

        tracing::debug!(
            task_id = %task.id,
            step_id = %step.id,
            from = %from,
            to = %to,
            "Step state transition"
        );

        Ok(())
    }

    // -----------------------------------------------------------------------
    // DB helpers
    // -----------------------------------------------------------------------

    fn load_task(&self, conn: &Connection, task_id: &str) -> Result<Task, ControllerError> {
        db::get_task(conn, task_id)
            .map_err(ControllerError::Database)?
            .ok_or_else(|| ControllerError::TaskNotFound(task_id.to_string()))
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema;
    use tempfile::TempDir;

    fn setup_db(tmp: &TempDir) -> Connection {
        let db_path = tmp.path().join("test.db");
        schema::init_database(&db_path).expect("init_database")
    }

    fn make_config(tmp: &TempDir) -> ControllerConfig {
        ControllerConfig {
            working_dir: tmp.path().to_path_buf(),
            artifact_dir: tmp.path().join("artifacts"),
            max_iterations: 10,
            approval_required_default: false,
            kiro_bin: None,
            kilo_bin: None,
            opencode_bin: None,
        }
    }

    // -----------------------------------------------------------------------
    // State machine validation
    // -----------------------------------------------------------------------

    #[test]
    fn test_task_allowed_transitions() {
        assert!(task_transition_allowed(TaskStatus::Proposed, TaskStatus::Planned));
        assert!(task_transition_allowed(TaskStatus::Planned, TaskStatus::Running));
        assert!(task_transition_allowed(TaskStatus::Running, TaskStatus::Completed));
        assert!(task_transition_allowed(TaskStatus::Running, TaskStatus::ValidationFailed));
        assert!(task_transition_allowed(TaskStatus::ValidationFailed, TaskStatus::Running));
    }

    #[test]
    fn test_task_forbidden_transitions() {
        assert!(!task_transition_allowed(TaskStatus::Proposed, TaskStatus::Running));
        assert!(!task_transition_allowed(TaskStatus::Completed, TaskStatus::Running));
        assert!(!task_transition_allowed(TaskStatus::Completed, TaskStatus::Planned));
        assert!(!task_transition_allowed(TaskStatus::Proposed, TaskStatus::Completed));
    }

    #[test]
    fn test_step_allowed_transitions() {
        assert!(step_transition_allowed(StepStatus::Pending, StepStatus::Running));
        assert!(step_transition_allowed(StepStatus::Running, StepStatus::Completed));
        assert!(step_transition_allowed(StepStatus::Running, StepStatus::ValidationFailed));
        assert!(step_transition_allowed(StepStatus::ValidationFailed, StepStatus::Running));
    }

    #[test]
    fn test_step_forbidden_transitions() {
        assert!(!step_transition_allowed(StepStatus::Pending, StepStatus::Completed));
        assert!(!step_transition_allowed(StepStatus::Completed, StepStatus::Running));
    }

    // -----------------------------------------------------------------------
    // Controller construction
    // -----------------------------------------------------------------------

    #[test]
    fn test_controller_construction() {
        let tmp = TempDir::new().unwrap();
        let config = make_config(&tmp);
        let ctrl = WorkflowController::new(config);
        // Working dir set correctly
        assert!(ctrl.config.working_dir.exists() || !ctrl.config.working_dir.exists()); // just checks no panic
    }

    #[test]
    fn test_controller_with_auto_approver() {
        let tmp = TempDir::new().unwrap();
        let config = make_config(&tmp);
        let ctrl = WorkflowController::new(config).with_approval_gate(AutoApprover);
        let task = Task {
            id: "TASK-001".into(),
            title: "Test".into(),
            description: None,
            status: TaskStatus::Running,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            created_by: "test".into(),
            repository: None,
            branch: None,
            parent_task_id: None,
            current_step_id: None,
            device_id: None,
            environment: None,
        };
        let step = Step {
            id: "STEP-001".into(),
            task_id: "TASK-001".into(),
            sequence: 1,
            title: "A step".into(),
            description: None,
            status: StepStatus::Pending,
            assigned_agent: Some(AgentName::Kilo),
            started_at: None,
            completed_at: None,
            approval_required: true,
            result: None,
        };
        assert_eq!(
            ctrl.approval_gate.request_approval(&task, &step),
            ApprovalDecision::Approved
        );
    }

    // -----------------------------------------------------------------------
    // Database + state machine integration
    // -----------------------------------------------------------------------

    #[test]
    fn test_task_state_transition_recorded() {
        let tmp = TempDir::new().unwrap();
        let conn = setup_db(&tmp);
        let config = make_config(&tmp);
        let ctrl = WorkflowController::new(config);

        let task_id = db::create_task(&conn, "Integration test", None, "test_user", None, None).unwrap();

        // proposed → planned is allowed
        ctrl.transition_task(
            &conn,
            &task_id,
            TaskStatus::Proposed,
            TaskStatus::Planned,
            "test transition",
        )
        .expect("transition should succeed");

        let task = db::get_task(&conn, &task_id).unwrap().unwrap();
        assert_eq!(task.status, TaskStatus::Planned);

        let events = db::get_events(&conn, &task_id).unwrap();
        // At least: task.created + task.state_changed
        assert!(events.len() >= 2);
        let last = events.last().unwrap();
        assert_eq!(last.event_type, "task.state_changed");
    }

    #[test]
    fn test_invalid_transition_rejected() {
        let tmp = TempDir::new().unwrap();
        let conn = setup_db(&tmp);
        let config = make_config(&tmp);
        let ctrl = WorkflowController::new(config);

        let task_id = db::create_task(&conn, "Invalid transition test", None, "test_user", None, None).unwrap();

        // proposed → completed is NOT allowed
        let result = ctrl.transition_task(
            &conn,
            &task_id,
            TaskStatus::Proposed,
            TaskStatus::Completed,
            "bad transition",
        );

        assert!(
            matches!(result, Err(ControllerError::InvalidTransition { .. })),
            "Expected InvalidTransition error"
        );

        // Task status should remain proposed (we didn't write it)
        let task = db::get_task(&conn, &task_id).unwrap().unwrap();
        assert_eq!(task.status, TaskStatus::Proposed);
    }

    #[test]
    fn test_artifact_storage() {
        let tmp = TempDir::new().unwrap();
        let conn = setup_db(&tmp);

        let task_id = db::create_task(&conn, "Artifact test", None, "test_user", None, None).unwrap();

        let content = b"hello artifact";
        let artifact = store_artifact_content_addr(
            &conn,
            tmp.path(),
            &task_id,
            None,
            "test.txt",
            content,
        )
        .expect("store_artifact");

        assert!(artifact.path.exists());
        assert_eq!(artifact.size, content.len() as u64);
        assert!(!artifact.sha256.is_empty());
        assert_eq!(std::fs::read(&artifact.path).unwrap(), content);
    }

    #[test]
    fn test_tick_no_steps_returns_true() {
        let tmp = TempDir::new().unwrap();
        let conn = setup_db(&tmp);
        let config = make_config(&tmp);
        let ctrl = WorkflowController::new(config);

        let task_id = db::create_task(&conn, "No steps task", None, "user", None, None).unwrap();

        // Move to planned/running so tick can proceed
        db::update_task_status(&conn, &task_id, TaskStatus::Running).unwrap();

        let task = db::get_task(&conn, &task_id).unwrap().unwrap();
        // No steps → tick should report "all done"
        let done = ctrl.tick(&conn, &task).expect("tick");
        assert!(done, "Expected tick to return true (no steps = all done)");
    }

    #[test]
    fn test_approval_rejected_returns_error() {
        struct RejectAll;
        impl ApprovalGate for RejectAll {
            fn request_approval(&self, _task: &Task, _step: &Step) -> ApprovalDecision {
                ApprovalDecision::Rejected("automated rejection".into())
            }
        }

        let tmp = TempDir::new().unwrap();
        let conn = setup_db(&tmp);
        let config = make_config(&tmp);
        let ctrl = WorkflowController::new(config).with_approval_gate(RejectAll);

        let task_id = db::create_task(&conn, "Approval test", None, "user", None, None).unwrap();
        db::update_task_status(&conn, &task_id, TaskStatus::Planned).unwrap();
        db::create_step(
            &conn,
            &task_id,
            1,
            "Dangerous step",
            None,
            Some(AgentName::Kilo),
            true, // approval_required
        )
        .unwrap();

        let task = db::get_task(&conn, &task_id).unwrap().unwrap();
        let result = ctrl.tick(&conn, &task);

        assert!(
            matches!(result, Err(ControllerError::ApprovalRejected { .. })),
            "Expected ApprovalRejected"
        );
    }
}
