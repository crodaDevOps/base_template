// Database schema initialization for ai-flow workflow controller
// Implements the durable SQLite ledger with tasks, steps, and events tables

use rusqlite::Connection;
use anyhow::Result;
use std::path::Path;

/// Initialize the SQLite database with the required schema
pub fn init_database(db_path: &Path) -> Result<Connection> {
    let conn = Connection::open(db_path)?;
    
// Create tasks table
    conn.execute(
        r#"
        CREATE TABLE IF NOT EXISTS tasks (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            description TEXT,
            status TEXT NOT NULL DEFAULT 'proposed',
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            created_by TEXT NOT NULL,
            repository TEXT,
            branch TEXT,
            parent_task_id TEXT,
            current_step_id TEXT,
            device_id TEXT,
            environment TEXT,
            FOREIGN KEY (parent_task_id) REFERENCES tasks(id)
        )
        "#,
        (),
    )?;
    
    // Create steps table
    conn.execute(
        r#"
        CREATE TABLE IF NOT EXISTS steps (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            sequence INTEGER NOT NULL,
            title TEXT NOT NULL,
            description TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            assigned_agent TEXT,
            started_at TEXT,
            completed_at TEXT,
            approval_required INTEGER NOT NULL DEFAULT 0,
            result TEXT,
            FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE
        )
        "#,
        (),
    )?;
    
    // Create events table (append-only)
    conn.execute(
        r#"
        CREATE TABLE IF NOT EXISTS events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL,
            step_id TEXT,
            timestamp TEXT NOT NULL,
            actor_type TEXT NOT NULL,
            actor_id TEXT NOT NULL,
            event_type TEXT NOT NULL,
            input_ref TEXT,
            output_ref TEXT,
            summary TEXT,
            metadata_json TEXT,
            FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE,
            FOREIGN KEY (step_id) REFERENCES steps(id) ON DELETE CASCADE
        )
        "#,
        (),
    )?;
    
    // Create artifacts table for tracking stored evidence
    conn.execute(
        r#"
        CREATE TABLE IF NOT EXISTS artifacts (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            task_id TEXT NOT NULL,
            step_id TEXT,
            path TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            size INTEGER NOT NULL,
            created_at TEXT NOT NULL,
            FOREIGN KEY (task_id) REFERENCES tasks(id) ON DELETE CASCADE,
            FOREIGN KEY (step_id) REFERENCES steps(id) ON DELETE CASCADE
        )
        "#,
        (),
    )?;
    
    // Create index for common queries
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_events_task_id ON events(task_id)",
        (),
    )?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_events_timestamp ON events(timestamp)",
        (),
    )?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_steps_task_id ON steps(task_id)",
        (),
    )?;
    
    Ok(conn)
}

/// Get the application data directory
pub fn get_app_data_dir() -> Result<std::path::PathBuf> {
    let data_dir = dirs::data_dir()
        .ok_or_else(|| anyhow::anyhow!("Could not determine data directory"))?;
    let ai_flow_dir = data_dir.join("ai-flow");
    
    std::fs::create_dir_all(&ai_flow_dir)?;
    Ok(ai_flow_dir)
}

/// Get the path to the workflow database
pub fn get_db_path() -> Result<std::path::PathBuf> {
    let app_dir = get_app_data_dir()?;
    Ok(app_dir.join("workflow.db"))
}

/// Generate a task ID in the format TASK-YYYYMMDD-NNN
pub fn generate_task_id() -> String {
    let now = chrono::Utc::now();
    let date_str = now.format("%Y%m%d");
    
    // For simplicity, using a counter from environment or UUID
    let counter = std::env::var("AI_FLOW_TASK_COUNTER")
        .ok()
        .and_then(|c| c.parse::<u32>().ok())
        .unwrap_or(1);
    
    format!("TASK-{}-{:03}", date_str, counter)
}

/// Generate a step ID in the format STEP-NN
pub fn generate_step_id(sequence: u32) -> String {
    format!("STEP-{:03}", sequence)
}

/// Generate a unique UUID for internal referencing
pub fn generate_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}
