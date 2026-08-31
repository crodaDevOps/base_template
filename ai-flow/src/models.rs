// Database models for ai-flow workflow controller

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Task status values
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    #[default]
    Proposed,
    Planned,
    AwaitingApproval,
    Running,
    Blocked,
    Paused,
    ValidationFailed,
    Completed,
    Cancelled,
}

impl std::fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TaskStatus::Proposed => write!(f, "proposed"),
            TaskStatus::Planned => write!(f, "planned"),
            TaskStatus::AwaitingApproval => write!(f, "awaiting_approval"),
            TaskStatus::Running => write!(f, "running"),
            TaskStatus::Blocked => write!(f, "blocked"),
            TaskStatus::Paused => write!(f, "paused"),
            TaskStatus::ValidationFailed => write!(f, "validation_failed"),
            TaskStatus::Completed => write!(f, "completed"),
            TaskStatus::Cancelled => write!(f, "cancelled"),
        }
    }
}

/// Step status values
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    #[default]
    Pending,
    Running,
    Completed,
    Blocked,
    Paused,
    ValidationFailed,
}

impl std::fmt::Display for StepStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepStatus::Pending => write!(f, "pending"),
            StepStatus::Running => write!(f, "running"),
            StepStatus::Completed => write!(f, "completed"),
            StepStatus::Blocked => write!(f, "blocked"),
            StepStatus::Paused => write!(f, "paused"),
            StepStatus::ValidationFailed => write!(f, "validation_failed"),
        }
    }
}

/// Actor types
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorType {
    User,
    Controller,
    Agent,
    System,
}

impl std::fmt::Display for ActorType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ActorType::User => write!(f, "user"),
            ActorType::Controller => write!(f, "controller"),
            ActorType::Agent => write!(f, "agent"),
            ActorType::System => write!(f, "system"),
        }
    }
}

/// Agent names
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentName {
    Kiro,
    Kilo,
    OpenCode,
}

/// Task record from the database
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub status: TaskStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub created_by: String,
    pub repository: Option<String>,
    pub branch: Option<String>,
    pub parent_task_id: Option<String>,
    pub current_step_id: Option<String>,
    pub device_id: Option<String>,
    pub environment: Option<String>,
}

/// Step record from the database
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub task_id: String,
    pub sequence: u32,
    pub title: String,
    pub description: Option<String>,
    pub status: StepStatus,
    pub assigned_agent: Option<AgentName>,
    pub started_at: Option<DateTime<Utc>>,
    pub completed_at: Option<DateTime<Utc>>,
    pub approval_required: bool,
    pub result: Option<String>,
}

/// Event record from the database
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: u64,
    pub task_id: String,
    pub step_id: Option<String>,
    pub timestamp: DateTime<Utc>,
    pub actor_type: ActorType,
    pub actor_id: String,
    pub event_type: String,
    pub input_ref: Option<String>,
    pub output_ref: Option<String>,
    pub summary: Option<String>,
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Artifact record from the database
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub id: u64,
    pub task_id: String,
    pub step_id: Option<String>,
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub created_at: DateTime<Utc>,
}
