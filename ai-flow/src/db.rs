// Database operations for ai-flow workflow controller

use crate::models::*;
use crate::schema::generate_task_id;
use anyhow::Result;
use std::collections::HashMap;

/// Insert a new task into the database
pub fn create_task(
    conn: &rusqlite::Connection,
    title: &str,
    description: Option<&str>,
    created_by: &str,
    device_id: Option<&str>,
    environment: Option<&str>,
) -> Result<String> {
    let id = generate_task_id();
    let now = chrono::Utc::now();
    
conn.execute(
        r#"
        INSERT INTO tasks (id, title, description, status, created_at, updated_at, created_by, repository, branch, parent_task_id, device_id, environment)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
        "#,
        (
            &id,
            title,
            description,
            "proposed",
            now.to_rfc3339(),
            now.to_rfc3339(),
            created_by,
            None::<String>, // repository
            None::<String>, // branch
            None::<String>, // parent_task_id
            device_id,
            environment,
        ),
    )?;
    
    // Log the task creation event
    log_event(
        conn,
        &id,
        None,
        ActorType::Controller,
        "ai-flow",
        "task.created",
        None,
        None,
        format!("Task {} created: {}", id, title),
        serde_json::json!({"title": title}),
    )?;
    
    Ok(id)
}

/// Insert a new step into the database
pub fn create_step(
    conn: &rusqlite::Connection,
    task_id: &str,
    sequence: u32,
    title: &str,
    description: Option<&str>,
    assigned_agent: Option<AgentName>,
    approval_required: bool,
) -> Result<String> {
    let id = crate::schema::generate_step_id(sequence);
    let _now = chrono::Utc::now();
    
    let agent_str = assigned_agent.map(|a| match a {
        AgentName::Kiro => "kiro",
        AgentName::Kilo => "kilo",
        AgentName::OpenCode => "opencode",
    });
    
    conn.execute(
        r#"
        INSERT INTO steps (id, task_id, sequence, title, description, status, assigned_agent, started_at, approval_required)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
        "#,
        (
            &id,
            task_id,
            sequence,
            title,
            description,
            "pending",
            agent_str,
            Option::<&str>::None,
            approval_required as i32,
        ),
    )?;
    
    Ok(id)
}

/// Log an event to the append-only events table
pub fn log_event(
    conn: &rusqlite::Connection,
    task_id: &str,
    step_id: Option<&str>,
    actor_type: ActorType,
    actor_id: &str,
    event_type: &str,
    input_ref: Option<&str>,
    output_ref: Option<&str>,
    summary: String,
    metadata: serde_json::Value,
) -> Result<u64> {
    let now = chrono::Utc::now();
    
    let actor_type_str = match actor_type {
        ActorType::User => "user",
        ActorType::Controller => "controller",
        ActorType::Agent => "agent",
        ActorType::System => "system",
    };
    
    let row_id = conn.execute(
        r#"
        INSERT INTO events (task_id, step_id, timestamp, actor_type, actor_id, event_type, input_ref, output_ref, summary, metadata_json)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
        "#,
        (
            task_id,
            step_id,
            now.to_rfc3339(),
            actor_type_str,
            actor_id,
            event_type,
            input_ref,
            output_ref,
            summary,
            metadata.to_string(),
        ),
    )?;
    
    Ok(row_id as u64)
}

/// Parse status from string
fn parse_task_status(s: &str) -> TaskStatus {
    match s {
        "proposed" => TaskStatus::Proposed,
        "planned" => TaskStatus::Planned,
        "awaiting_approval" => TaskStatus::AwaitingApproval,
        "running" => TaskStatus::Running,
        "blocked" => TaskStatus::Blocked,
        "paused" => TaskStatus::Paused,
        "validation_failed" => TaskStatus::ValidationFailed,
        "completed" => TaskStatus::Completed,
        "cancelled" => TaskStatus::Cancelled,
        _ => TaskStatus::Proposed,
    }
}

fn parse_step_status(s: &str) -> StepStatus {
    match s {
        "pending" => StepStatus::Pending,
        "running" => StepStatus::Running,
        "completed" => StepStatus::Completed,
        "blocked" => StepStatus::Blocked,
        "paused" => StepStatus::Paused,
        "validation_failed" => StepStatus::ValidationFailed,
        _ => StepStatus::Pending,
    }
}

fn parse_actor_type(s: &str) -> ActorType {
    match s {
        "user" => ActorType::User,
        "controller" => ActorType::Controller,
        "agent" => ActorType::Agent,
        "system" => ActorType::System,
        _ => ActorType::System,
    }
}

/// Get a task by ID
pub fn get_task(conn: &rusqlite::Connection, task_id: &str) -> Result<Option<Task>> {
    let mut stmt = conn.prepare(
        r#"
        SELECT id, title, description, status, created_at, updated_at, created_by, repository, branch, parent_task_id, current_step_id
        FROM tasks WHERE id = ?1
        "#
    )?;
    
    let mut rows = stmt.query([task_id])?;
    
    if let Some(row) = rows.next()? {
        let task = Task {
            id: row.get::<_, String>(0)?,
            title: row.get::<_, String>(1)?,
            description: row.get::<_, Option<String>>(2)?,
            status: parse_task_status(&row.get::<_, String>(3)?),
            created_at: row.get::<_, String>(4)?.parse()?,
            updated_at: row.get::<_, String>(5)?.parse()?,
            created_by: row.get::<_, String>(6)?,
            repository: row.get::<_, Option<String>>(7)?,
            branch: row.get::<_, Option<String>>(8)?,
            parent_task_id: row.get::<_, Option<String>>(9)?,
            current_step_id: row.get::<_, Option<String>>(10)?,
            device_id: row.get::<_, Option<String>>(11)?,
            environment: row.get::<_, Option<String>>(12)?,
        };
        Ok(Some(task))
    } else {
        Ok(None)
    }
}

/// Get all steps for a task
pub fn get_steps(conn: &rusqlite::Connection, task_id: &str) -> Result<Vec<Step>> {
    let mut stmt = conn.prepare(
        r#"
        SELECT id, task_id, sequence, title, description, status, assigned_agent, started_at, completed_at, approval_required, result
        FROM steps WHERE task_id = ?1 ORDER BY sequence
        "#
    )?;
    
    let mut rows = stmt.query([task_id])?;
    
    let mut steps = Vec::new();
    
    while let Some(row) = rows.next()? {
        let agent_opt: Option<String> = row.get(6)?;
        let assigned_agent = agent_opt.as_deref().map(|a| match a {
            "kiro" => AgentName::Kiro,
            "kilo" => AgentName::Kilo,
            "opencode" => AgentName::OpenCode,
            _ => AgentName::Kiro,
        });
        
        let started_at: Option<String> = row.get(7)?;
        let completed_at: Option<String> = row.get(8)?;
        
        steps.push(Step {
            id: row.get::<_, String>(0)?,
            task_id: row.get::<_, String>(1)?,
            sequence: row.get::<_, u32>(2)?,
            title: row.get::<_, String>(3)?,
            description: row.get::<_, Option<String>>(4)?,
            status: parse_step_status(&row.get::<_, String>(5)?),
            assigned_agent,
            started_at: started_at.map(|s| s.parse()).transpose()?,
            completed_at: completed_at.map(|s| s.parse()).transpose()?,
            approval_required: row.get::<_, i32>(9)? != 0,
            result: row.get::<_, Option<String>>(10)?,
        });
    }
    
    Ok(steps)
}

/// Get events for a task
pub fn get_events(conn: &rusqlite::Connection, task_id: &str) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare(
        r#"
        SELECT id, task_id, step_id, timestamp, actor_type, actor_id, event_type, input_ref, output_ref, summary, metadata_json
        FROM events WHERE task_id = ?1 ORDER BY timestamp
        "#
    )?;
    
    let mut rows = stmt.query([task_id])?;
    
    let mut events = Vec::new();
    
    while let Some(row) = rows.next()? {
        let metadata_str: String = row.get(10)?;
        let metadata: HashMap<String, serde_json::Value> = serde_json::from_str(&metadata_str)
            .unwrap_or_default();
        
        events.push(Event {
            id: row.get::<_, u64>(0)?,
            task_id: row.get::<_, String>(1)?,
            step_id: row.get::<_, Option<String>>(2)?,
            timestamp: row.get::<_, String>(3)?.parse()?,
            actor_type: parse_actor_type(&row.get::<_, String>(4)?),
            actor_id: row.get::<_, String>(5)?,
            event_type: row.get::<_, String>(6)?,
            input_ref: row.get::<_, Option<String>>(7)?,
            output_ref: row.get::<_, Option<String>>(8)?,
            summary: row.get::<_, Option<String>>(9)?,
            metadata,
        });
    }
    
    Ok(events)
}

/// Update task status
pub fn update_task_status(
    conn: &rusqlite::Connection,
    task_id: &str,
    new_status: TaskStatus,
) -> Result<()> {
    let now = chrono::Utc::now();
    
    let status_str = match new_status {
        TaskStatus::Proposed => "proposed",
        TaskStatus::Planned => "planned",
        TaskStatus::AwaitingApproval => "awaiting_approval",
        TaskStatus::Running => "running",
        TaskStatus::Blocked => "blocked",
        TaskStatus::Paused => "paused",
        TaskStatus::ValidationFailed => "validation_failed",
        TaskStatus::Completed => "completed",
        TaskStatus::Cancelled => "cancelled",
    };
    
    conn.execute(
        r#"
        UPDATE tasks SET status = ?1, updated_at = ?2 WHERE id = ?3
        "#,
        (status_str, now.to_rfc3339(), task_id),
    )?;
    
    Ok(())
}

/// Update step status
pub fn update_step_status(
    conn: &rusqlite::Connection,
    step_id: &str,
    new_status: StepStatus,
    completed_at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<()> {
    let status_str = match new_status {
        StepStatus::Pending => "pending",
        StepStatus::Running => "running",
        StepStatus::Completed => "completed",
        StepStatus::Blocked => "blocked",
        StepStatus::Paused => "paused",
        StepStatus::ValidationFailed => "validation_failed",
    };
    
    let completed_at_str = completed_at.map(|t| t.to_rfc3339());
    
    conn.execute(
        r#"
        UPDATE steps SET status = ?1, completed_at = ?2 WHERE id = ?3
        "#,
        (status_str, completed_at_str, step_id),
    )?;
    
    Ok(())
}
