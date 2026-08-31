// Main entry point for ai-flow CLI
//
// Commands:
//   start   – create a task and run the full workflow
//   status  – list recent tasks with step progress
//   show    – detailed view of a single task
//   approve – approve a step that is awaiting approval
//   reject  – reject a step that is awaiting approval
//   pause   – pause a running task
//   resume  – resume a paused task
//   history – show event log for a task
//   export  – export a task to Markdown or JSON

// In a Cargo package with both lib.rs and main.rs the binary accesses its own
// library via `use <crate>::...` where <crate> is the package name (dashes
// converted to underscores).
use ai_flow::{db, models, schema};
use ai_flow::controller::{CliApprover, AutoApprover, ControllerConfig, WorkflowController};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use rusqlite::Connection;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// CLI definition
// ---------------------------------------------------------------------------

#[derive(Parser)]
#[command(name = "ai-flow")]
#[command(version)]
#[command(about = "Workflow controller for multi-agent AI systems", long_about = None)]
struct Cli {
    /// Path to the workflow database (default: ~/.local/share/ai-flow/workflow.db)
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new task and run the workflow
    Start {
        /// Short title for the task
        #[arg(short, long)]
        title: String,

        /// Optional longer description
        #[arg(short, long)]
        description: Option<String>,

        /// Working directory (defaults to current directory)
        #[arg(short, long, value_name = "DIR")]
        workdir: Option<PathBuf>,

        /// Skip all approval gates (useful for testing / CI)
        #[arg(long)]
        auto: bool,

        /// Only create the task record; do not execute the workflow
        #[arg(long)]
        no_run: bool,
    },

    /// List recent tasks with step progress
    Status {
        /// Number of tasks to show (default: 10)
        #[arg(short, long, default_value_t = 10)]
        limit: usize,
    },

    /// Show detailed status for a task
    Show {
        /// Task ID (e.g. TASK-20260831-001)
        task_id: String,
    },

    /// Approve the currently awaiting step for a task
    Approve {
        /// Task ID
        task_id: String,

        /// Optional justification / note
        #[arg(short, long)]
        note: Option<String>,
    },

    /// Reject the currently awaiting step for a task
    Reject {
        /// Task ID
        task_id: String,

        /// Reason for rejection (required)
        #[arg(short, long)]
        reason: String,
    },

    /// Pause a running task
    Pause {
        /// Task ID
        task_id: String,

        /// Optional reason
        #[arg(short, long)]
        reason: Option<String>,
    },

    /// Resume a paused task
    Resume {
        /// Task ID
        task_id: String,

        /// Skip all approval gates when resuming
        #[arg(long)]
        auto: bool,
    },

    /// Show the event history for a task
    History {
        /// Task ID
        task_id: String,
    },

    /// Export a task to Markdown or JSON
    Export {
        /// Task ID
        task_id: String,

        /// Output format
        #[arg(short, long, default_value = "markdown")]
        format: ExportFormat,

        /// Output file path (defaults to stdout)
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },
}

#[derive(Clone, ValueEnum)]
enum ExportFormat {
    Markdown,
    Json,
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();

    let cli = Cli::parse();

    // Resolve DB path — CLI flag overrides default.
    let db_path = match cli.db {
        Some(p) => p,
        None => schema::get_db_path()?,
    };

    match cli.command {
        Commands::Start { title, description, workdir, auto, no_run } => {
            cmd_start(&db_path, title, description, workdir, auto, no_run)
        }
        Commands::Status { limit } => cmd_status(&db_path, limit),
        Commands::Show { task_id } => cmd_show(&db_path, &task_id),
        Commands::Approve { task_id, note } => cmd_approve(&db_path, &task_id, note),
        Commands::Reject { task_id, reason } => cmd_reject(&db_path, &task_id, &reason),
        Commands::Pause { task_id, reason } => cmd_pause(&db_path, &task_id, reason),
        Commands::Resume { task_id, auto } => cmd_resume(&db_path, &task_id, auto),
        Commands::History { task_id } => cmd_history(&db_path, &task_id),
        Commands::Export { task_id, format, output } => {
            cmd_export(&db_path, &task_id, format, output)
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Open (and initialise) the database.
fn open_db(db_path: &PathBuf) -> Result<Connection> {
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    schema::init_database(db_path)
}

/// Require that a DB exists already (for read-only commands).
fn open_db_existing(db_path: &PathBuf) -> Result<Connection> {
    if !db_path.exists() {
        bail!("No workflow database found. Run 'ai-flow start' to create a task.");
    }
    Ok(Connection::open(db_path)?)
}

/// Convenience: load a task or bail with a human-friendly message.
fn require_task(conn: &Connection, task_id: &str) -> Result<models::Task> {
    db::get_task(conn, task_id)?
        .with_context(|| format!("Task '{}' not found.", task_id))
}

/// Unicode status icon for a task status.
fn task_status_icon(status: &models::TaskStatus) -> &'static str {
    use models::TaskStatus::*;
    match status {
        Proposed => "○",
        Planned => "◷",
        AwaitingApproval => "⏳",
        Running => "▶",
        Blocked => "✖",
        Paused => "⏸",
        ValidationFailed => "✗",
        Completed => "✔",
        Cancelled => "⊘",
    }
}

/// Unicode status icon for a step status.
fn step_status_icon(status: &models::StepStatus) -> &'static str {
    use models::StepStatus::*;
    match status {
        Pending => "·",
        Running => "▶",
        Completed => "✔",
        Blocked => "✖",
        Paused => "⏸",
        ValidationFailed => "✗",
    }
}

/// Render a compact step progress bar like  [✔✔▶··]
fn step_progress(steps: &[models::Step]) -> String {
    if steps.is_empty() {
        return "(no steps)".to_string();
    }
    let icons: String = steps.iter().map(|s| step_status_icon(&s.status)).collect();
    format!("[{}]", icons)
}

// ---------------------------------------------------------------------------
// Command implementations
// ---------------------------------------------------------------------------

/// `start` — create and (optionally) run a task.
fn cmd_start(
    db_path: &PathBuf,
    title: String,
    description: Option<String>,
    workdir: Option<PathBuf>,
    auto: bool,
    no_run: bool,
) -> Result<()> {
    let conn = open_db(db_path)?;

    let task_id = db::create_task(&conn, &title, description.as_deref(), "user", None, None)?;

    println!("✔ Task created");
    println!("  ID    : {}", task_id);
    println!("  Title : {}", title);
    if let Some(d) = &description {
        println!("  Desc  : {}", d);
    }

    if no_run {
        println!("\nRun 'ai-flow show {}' to see details.", task_id);
        return Ok(());
    }

    // Resolve working directory and artifact directory
    let working_dir = workdir
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    let artifact_dir = db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("artifacts");

    let config = ControllerConfig::new(&working_dir, &artifact_dir);

    println!("\n▶ Running workflow{}…", if auto { " (auto-approve)" } else { "" });

    let controller = if auto {
        WorkflowController::new(config).with_approval_gate(AutoApprover)
    } else {
        WorkflowController::new(config).with_approval_gate(CliApprover)
    };

    match controller.run_task(&conn, &task_id) {
        Ok(final_status) => {
            println!("\n{} Workflow finished — status: {}", task_status_icon(&final_status), final_status);
            println!("\nRun 'ai-flow show {}' for details.", task_id);
        }
        Err(e) => {
            eprintln!("\n✖ Workflow stopped: {}", e);
            eprintln!("\nRun 'ai-flow show {}' to inspect the current state.", task_id);
            // Non-fatal: the task record exists and the user can resume/inspect.
            std::process::exit(1);
        }
    }

    Ok(())
}

/// `status` — list recent tasks with a step-progress summary.
fn cmd_status(db_path: &PathBuf, limit: usize) -> Result<()> {
    let conn = open_db_existing(db_path)?;

    let mut stmt = conn.prepare(
        "SELECT id, title, status FROM tasks ORDER BY created_at DESC LIMIT ?1",
    )?;

    let mut rows = stmt.query([limit as i64])?;

    println!("{:<22} {:<10} {:<30} {}", "ID", "STATUS", "TITLE", "PROGRESS");
    println!("{}", "─".repeat(90));

    let mut count = 0;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let title: String = row.get(1)?;
        let status_str: String = row.get(2)?;

        // Re-open a shared-cache connection just to read steps.
        let steps = db::get_steps(&conn, &id)?;
        let status = db::get_task(&conn, &id)?
            .map(|t| t.status)
            .unwrap_or(models::TaskStatus::Proposed);
        let _ = status_str; // we use the parsed enum for the icon

        let progress = step_progress(&steps);
        let completed = steps.iter().filter(|s| s.status == models::StepStatus::Completed).count();
        let total = steps.len();

        println!(
            "{} {:<20} {:<10} {:<30} {} {}/{}",
            task_status_icon(&status),
            id,
            status,
            if title.len() > 30 { format!("{}…", &title[..29]) } else { title.clone() },
            progress,
            completed,
            total,
        );
        count += 1;
    }

    if count == 0 {
        println!("(no tasks yet — run 'ai-flow start' to create one)");
    }

    Ok(())
}

/// `show` — detailed task view.
fn cmd_show(db_path: &PathBuf, task_id: &str) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let task = require_task(&conn, task_id)?;
    let steps = db::get_steps(&conn, task_id)?;

    println!("╔══════════════════════════════════════════════════════════════╗");
    println!("║  Task: {:<54} ║", task.id);
    println!("╠══════════════════════════════════════════════════════════════╣");
    println!("║  Title  : {:<51} ║", task.title);
    println!("║  Status : {} {:<49} ║", task_status_icon(&task.status), task.status);
    println!("║  Created: {:<51} ║", task.created_at.format("%Y-%m-%d %H:%M:%S UTC"));
    println!("║  Updated: {:<51} ║", task.updated_at.format("%Y-%m-%d %H:%M:%S UTC"));
    if let Some(desc) = &task.description {
        let truncated = if desc.len() > 51 { format!("{}…", &desc[..50]) } else { desc.clone() };
        println!("║  Desc   : {:<51} ║", truncated);
    }
    println!("╠══════════════════════════════════════════════════════════════╣");

    if steps.is_empty() {
        println!("║  (no steps yet)                                              ║");
    } else {
        let completed = steps.iter().filter(|s| s.status == models::StepStatus::Completed).count();
        println!("║  Steps: {}/{:<53} ║", completed, steps.len());
        println!("║  {:<59} ║", "");

        for step in &steps {
            let agent = step
                .assigned_agent
                .as_ref()
                .map(|a| format!("{:?}", a).to_lowercase())
                .unwrap_or_else(|| "—".to_string());

            let approval_marker = if step.approval_required { " 🔒" } else { "   " };

            println!(
                "║  {} {:>2}. {:<40} {:>8}{} ║",
                step_status_icon(&step.status),
                step.sequence,
                if step.title.len() > 40 {
                    format!("{}…", &step.title[..39])
                } else {
                    step.title.clone()
                },
                agent,
                approval_marker,
            );
        }
    }

    println!("╚══════════════════════════════════════════════════════════════╝");

    // Approval hint
    if task.status == models::TaskStatus::AwaitingApproval {
        println!("\n⏳ This task is awaiting approval.");
        println!("   Approve : ai-flow approve {}", task.id);
        println!("   Reject  : ai-flow reject  {} --reason \"<reason>\"", task.id);
    } else if task.status == models::TaskStatus::Paused {
        println!("\n⏸  This task is paused.");
        println!("   Resume  : ai-flow resume {}", task.id);
    } else if task.status == models::TaskStatus::Blocked {
        println!("\n✖  This task is blocked. Inspect the history then resume:");
        println!("   History : ai-flow history {}", task.id);
        println!("   Resume  : ai-flow resume {}", task.id);
    }

    Ok(())
}

/// `approve` — approve the step currently awaiting approval.
fn cmd_approve(db_path: &PathBuf, task_id: &str, note: Option<String>) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let task = require_task(&conn, task_id)?;

    // Find the step that is awaiting approval (pending and approval_required)
    let steps = db::get_steps(&conn, task_id)?;
    let pending_step = steps
        .iter()
        .find(|s| s.status == models::StepStatus::Pending && s.approval_required);

    match (task.status, pending_step) {
        (models::TaskStatus::AwaitingApproval, Some(step)) => {
            let summary = note.as_deref().unwrap_or("Approved by user via CLI");

            // Transition task → running
            db::update_task_status(&conn, task_id, models::TaskStatus::Running)?;
            db::log_event(
                &conn,
                task_id,
                Some(&step.id),
                models::ActorType::User,
                "user",
                "step.approved",
                None,
                None,
                format!("Step [{}] '{}' approved: {}", step.sequence, step.title, summary),
                serde_json::json!({ "note": note }),
            )?;

            println!("✔ Approved step [{}] '{}'", step.sequence, step.title);
            println!("  Task '{}' is now running.", task_id);
            println!("\n  To run the next step: ai-flow resume {}", task_id);
        }
        (models::TaskStatus::AwaitingApproval, None) => {
            bail!(
                "Task '{}' is awaiting approval but no approvable step was found. \
                 Use 'ai-flow history {}' to investigate.",
                task_id, task_id
            );
        }
        _ => {
            bail!(
                "Task '{}' is in state '{}', not 'awaiting_approval'. \
                 Nothing to approve.",
                task_id, task.status
            );
        }
    }

    Ok(())
}

/// `reject` — reject the step currently awaiting approval.
fn cmd_reject(db_path: &PathBuf, task_id: &str, reason: &str) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let task = require_task(&conn, task_id)?;

    let steps = db::get_steps(&conn, task_id)?;
    let pending_step = steps
        .iter()
        .find(|s| s.status == models::StepStatus::Pending && s.approval_required);

    match (task.status, pending_step) {
        (models::TaskStatus::AwaitingApproval, Some(step)) => {
            db::update_task_status(&conn, task_id, models::TaskStatus::Blocked)?;
            db::log_event(
                &conn,
                task_id,
                Some(&step.id),
                models::ActorType::User,
                "user",
                "step.rejected",
                None,
                None,
                format!("Step [{}] '{}' rejected: {}", step.sequence, step.title, reason),
                serde_json::json!({ "reason": reason }),
            )?;

            println!("✖ Rejected step [{}] '{}'", step.sequence, step.title);
            println!("  Reason: {}", reason);
            println!("  Task '{}' is now blocked.", task_id);
        }
        (models::TaskStatus::AwaitingApproval, None) => {
            bail!(
                "Task '{}' is awaiting approval but no approvable step was found.",
                task_id
            );
        }
        _ => {
            bail!(
                "Task '{}' is in state '{}', not 'awaiting_approval'.",
                task_id, task.status
            );
        }
    }

    Ok(())
}

/// `pause` — pause a running task.
fn cmd_pause(db_path: &PathBuf, task_id: &str, reason: Option<String>) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let task = require_task(&conn, task_id)?;

    if task.status != models::TaskStatus::Running {
        bail!(
            "Task '{}' is not running (current status: {}). Only running tasks can be paused.",
            task_id, task.status
        );
    }

    db::update_task_status(&conn, task_id, models::TaskStatus::Paused)?;
    db::log_event(
        &conn,
        task_id,
        None,
        models::ActorType::User,
        "user",
        "task.paused",
        None,
        None,
        reason.clone().unwrap_or_else(|| "Paused by user via CLI".to_string()),
        serde_json::json!({ "reason": reason }),
    )?;

    println!("⏸  Task '{}' paused.", task_id);
    println!("   Resume with: ai-flow resume {}", task_id);

    Ok(())
}

/// `resume` — resume a paused or blocked task.
fn cmd_resume(db_path: &PathBuf, task_id: &str, auto: bool) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let task = require_task(&conn, task_id)?;

    match task.status {
        models::TaskStatus::Paused | models::TaskStatus::Blocked => {}
        _ => bail!(
            "Task '{}' is in state '{}'. Only paused or blocked tasks can be resumed.",
            task_id, task.status
        ),
    }

    db::update_task_status(&conn, task_id, models::TaskStatus::Running)?;
    db::log_event(
        &conn,
        task_id,
        None,
        models::ActorType::User,
        "user",
        "task.resumed",
        None,
        None,
        "Resumed by user via CLI".to_string(),
        serde_json::json!({ "auto": auto }),
    )?;

    println!("▶ Task '{}' resumed.", task_id);

    // Re-run the workflow from the current state.
    let working_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let artifact_dir = db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("artifacts");

    let config = ControllerConfig::new(&working_dir, &artifact_dir);

    println!("▶ Continuing workflow{}…", if auto { " (auto-approve)" } else { "" });

    let controller = if auto {
        WorkflowController::new(config).with_approval_gate(AutoApprover)
    } else {
        WorkflowController::new(config).with_approval_gate(CliApprover)
    };

    match controller.run_task(&conn, task_id) {
        Ok(final_status) => {
            println!("\n{} Workflow finished — status: {}", task_status_icon(&final_status), final_status);
        }
        Err(e) => {
            eprintln!("\n✖ Workflow stopped: {}", e);
            std::process::exit(1);
        }
    }

    Ok(())
}

/// `history` — show the event log for a task.
fn cmd_history(db_path: &PathBuf, task_id: &str) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let _task = require_task(&conn, task_id)?; // validates the task exists

    let events = db::get_events(&conn, task_id)?;

    if events.is_empty() {
        println!("No events recorded for task '{}'.", task_id);
        return Ok(());
    }

    println!("History for {}:", task_id);
    println!("{}", "─".repeat(80));

    for event in &events {
        println!(
            "[{}] {:<12} {:<10} {}",
            event.timestamp.format("%H:%M:%S"),
            event.event_type,
            format!("({})", event.actor_id),
            event.summary.as_deref().unwrap_or("—"),
        );
    }

    println!("{}", "─".repeat(80));
    println!("{} events total.", events.len());

    Ok(())
}

/// `export` — serialize a task to Markdown or JSON.
fn cmd_export(
    db_path: &PathBuf,
    task_id: &str,
    format: ExportFormat,
    output: Option<PathBuf>,
) -> Result<()> {
    let conn = open_db_existing(db_path)?;
    let task = require_task(&conn, task_id)?;
    let steps = db::get_steps(&conn, task_id)?;
    let events = db::get_events(&conn, task_id)?;

    let content = match format {
        ExportFormat::Markdown => export_markdown(&task, &steps, &events),
        ExportFormat::Json => export_json(&task, &steps, &events)?,
    };

    match output {
        Some(path) => {
            std::fs::write(&path, &content)
                .with_context(|| format!("Writing export to {:?}", path))?;
            println!("✔ Exported to {}", path.display());
        }
        None => print!("{}", content),
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Export formatters
// ---------------------------------------------------------------------------

fn export_markdown(
    task: &models::Task,
    steps: &[models::Step],
    events: &[models::Event],
) -> String {
    let mut out = String::new();

    out.push_str(&format!("# Task: {}\n\n", task.title));
    out.push_str(&format!("**ID:** {}  \n", task.id));
    out.push_str(&format!("**Status:** {}  \n", task.status));
    out.push_str(&format!(
        "**Created:** {}  \n",
        task.created_at.format("%Y-%m-%d %H:%M:%S UTC")
    ));
    out.push_str(&format!(
        "**Updated:** {}  \n",
        task.updated_at.format("%Y-%m-%d %H:%M:%S UTC")
    ));
    if let Some(desc) = &task.description {
        out.push_str(&format!("\n## Description\n\n{}\n", desc));
    }

    // Steps
    out.push_str("\n## Steps\n\n");
    if steps.is_empty() {
        out.push_str("_(no steps)_\n");
    } else {
        let completed = steps.iter().filter(|s| s.status == models::StepStatus::Completed).count();
        out.push_str(&format!("Progress: **{}/{}** steps completed\n\n", completed, steps.len()));

        out.push_str("| # | Title | Agent | Status | Approval |\n");
        out.push_str("|---|-------|-------|--------|----------|\n");

        for step in steps {
            let agent = step
                .assigned_agent
                .as_ref()
                .map(|a| format!("{:?}", a))
                .unwrap_or_else(|| "—".to_string());
            let approval = if step.approval_required { "Required" } else { "—" };

            out.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                step.sequence, step.title, agent, step.status, approval
            ));
        }
    }

    // Event log
    out.push_str("\n## Event Log\n\n");
    if events.is_empty() {
        out.push_str("_(no events)_\n");
    } else {
        out.push_str("| Time | Event | Actor | Summary |\n");
        out.push_str("|------|-------|-------|---------|\n");
        for event in events {
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                event.timestamp.format("%H:%M:%S"),
                event.event_type,
                event.actor_id,
                event.summary.as_deref().unwrap_or("—"),
            ));
        }
    }

    out
}

fn export_json(
    task: &models::Task,
    steps: &[models::Step],
    events: &[models::Event],
) -> Result<String> {
    let payload = serde_json::json!({
        "task": task,
        "steps": steps,
        "events": events,
    });
    Ok(serde_json::to_string_pretty(&payload)?)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    fn tmp_db() -> (NamedTempFile, Connection) {
        let file = NamedTempFile::new().unwrap();
        let conn = schema::init_database(file.path()).unwrap();
        (file, conn)
    }

    #[test]
    fn test_step_progress_empty() {
        assert_eq!(step_progress(&[]), "(no steps)");
    }

    #[test]
    fn test_step_progress_mixed() {
        use models::{Step, StepStatus, AgentName};
        let make = |status: StepStatus, seq: u32| Step {
            id: format!("STEP-{:03}", seq),
            task_id: "T1".into(),
            sequence: seq,
            title: "t".into(),
            description: None,
            status,
            assigned_agent: Some(AgentName::Kilo),
            started_at: None,
            completed_at: None,
            approval_required: false,
            result: None,
        };
        let steps = vec![
            make(StepStatus::Completed, 1),
            make(StepStatus::Running, 2),
            make(StepStatus::Pending, 3),
        ];
        let p = step_progress(&steps);
        assert!(p.starts_with('['));
        assert!(p.ends_with(']'));
        assert!(p.contains('✔'));
        assert!(p.contains('▶'));
        assert!(p.contains('·'));
    }

    #[test]
    fn test_create_and_show_task() {
        let (_file, conn) = tmp_db();
        let id = db::create_task(&conn, "Test task", Some("desc"), "user", None, None).unwrap();
        let task = db::get_task(&conn, &id).unwrap().unwrap();
        assert_eq!(task.title, "Test task");
        assert_eq!(task.status, models::TaskStatus::Proposed);
    }

    #[test]
    fn test_export_markdown_empty_steps() {
        let task = models::Task {
            id: "TASK-20260831-001".into(),
            title: "Hello".into(),
            description: Some("World".into()),
            status: models::TaskStatus::Proposed,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            created_by: "user".into(),
            repository: None,
            branch: None,
            parent_task_id: None,
            current_step_id: None,
            device_id: None,
            environment: None,
        };
        let md = export_markdown(&task, &[], &[]);
        assert!(md.contains("# Task: Hello"));
        assert!(md.contains("_(no steps)_"));
    }

    #[test]
    fn test_export_json_roundtrip() {
        let task = models::Task {
            id: "TASK-20260831-002".into(),
            title: "JSON export".into(),
            description: None,
            status: models::TaskStatus::Completed,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
            created_by: "user".into(),
            repository: None,
            branch: None,
            parent_task_id: None,
            current_step_id: None,
            device_id: None,
            environment: None,
        };
        let json_str = export_json(&task, &[], &[]).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["task"]["id"], "TASK-20260831-002");
        assert_eq!(parsed["steps"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn test_approve_non_awaiting_task_errors() {
        let file = NamedTempFile::new().unwrap();
        let db_path = file.path().to_path_buf();
        let conn = schema::init_database(&db_path).unwrap();
        let id = db::create_task(&conn, "T", None, "user", None, None).unwrap();
        drop(conn);

        // Task is 'proposed', not 'awaiting_approval' — should bail
        let result = cmd_approve(&db_path, &id, None);
        assert!(result.is_err());
        let msg = format!("{}", result.unwrap_err());
        assert!(msg.contains("awaiting_approval"));
    }

    #[test]
    fn test_pause_non_running_task_errors() {
        let file = NamedTempFile::new().unwrap();
        let db_path = file.path().to_path_buf();
        let conn = schema::init_database(&db_path).unwrap();
        let id = db::create_task(&conn, "T", None, "user", None, None).unwrap();
        drop(conn);

        let result = cmd_pause(&db_path, &id, None);
        assert!(result.is_err());
    }

    #[test]
    fn test_status_empty_db() {
        let file = NamedTempFile::new().unwrap();
        let db_path = file.path().to_path_buf();
        schema::init_database(&db_path).unwrap();
        // Should succeed (empty output) rather than panicking
        let result = cmd_status(&db_path, 10);
        assert!(result.is_ok());
    }
}
