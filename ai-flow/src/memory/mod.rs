# Memory Management Traits and Core Data Types

/// Memory data structure for persistent storage across devices
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemData {
    /// The actual content/data stored
    pub content: String,
    /// Type/category of the memory (e.g., "workflow-context", "agent-output", "interaction-log")
    pub data_type: String,
    /// Optional metadata for filtering and querying
    pub metadata: Option<serde_json::Value>,
    /// Timestamp when this memory was created
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// Timestamp when this memory was last updated
    pub updated_at: chrono::DateTime<chrono::Utc>,
    /// Version for conflict resolution
    pub version: u32,
    /// Source device identifier
    pub device_id: String,
    /// Checksum for data integrity verification
    pub checksum: String,
}

impl MemData {
    /// Create new memory data
    pub fn new(
        content: String,
        data_type: String,
        metadata: Option<serde_json::Value>,
    ) -> Self {
        let now = chrono::Utc::now();
        let checksum = compute_checksum(&content);
        
        Self {
            content,
            data_type,
            metadata,
            created_at: now,
            updated_at: now,
            version: 1,
            device_id: get_device_id(),
            checksum,
        }
    }
    
    /// Update existing memory data
    pub fn update(&mut self, new_content: String) {
        self.content = new_content;
        self.updated_at = chrono::Utc::now();
        self.version += 1;
        self.checksum = compute_checksum(&self.content);
    }
    
    /// Verify data integrity
    pub fn verify(&self) -> bool {
        let computed = compute_checksum(&self.content);
        computed == self.checksum
    }
}

/// Trait for memory storage backends
#[async_trait::async_trait]
pub trait MemoryBackend: Send + Sync {
    /// Read data by key
    async fn read(&self, key: &str) -> Result<MemData, MemoryError>;
    
    /// Write data to storage
    async fn write(&self, key: &str, data: &MemData) -> Result<(), MemoryError>;
    
    /// List keys with optional prefix filtering
    async fn list(&self, prefix: &str) -> Result<Vec<String>, MemoryError>;
    
    /// Delete data by key
    async fn delete(&self, key: &str) -> Result<(), MemoryError>;
    
    /// Synchronize with another backend
    async fn sync(&self, target: &dyn MemoryBackend) -> Result<SyncResult, MemoryError>;
    
    /// Get backend information
    fn info(&self) -> BackendInfo;
}

/// Memory backend information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendInfo {
    pub backend_type: String,
    pub device_id: String,
    pub capacity: Option<u64>,
    pub used_space: u64,
    pub last_sync: Option<chrono::DateTime<chrono::Utc>>,
}

/// Memory errors
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("Storage backend error: {0}")]
    BackendError(String),
    
    #[error("Key not found: {0}")]
    KeyNotFound(String),
    
    #[error("Data integrity check failed")]
    IntegrityError,
    
    #[error("Conflict detected: {0}")]
    ConflictError(String),
    
    #[error("Authentication required for {0} operations")]
    AuthError(String),
    
    #[error("Serialization error: {0}")]
    SerializationError(#[from] serde_json::Error),
    
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
    
    #[error("Network error: {0}")]
    NetworkError(String),
}

/// Sync result information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncResult {
    pub synced: u32,
    pub conflicts: u32,
    pub new_data: u32,
    pub errors: Vec<String>,
    pub duration_ms: u64,
    pub timestamp: chrono::DateTime<chrono::Utc>,
}

/// Conflict resolution strategy
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum ConflictResolution {
    LastWriterWins,
    FirstWriterWins,
    ManualReview,
    Merge,
    Abort,
}

/// Local state tracking
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalState {
    pub device_id: String,
    pub last_sync: Option<chrono::DateTime<chrono::Utc>>,
    pub pending_operations: Vec<PendingOperation>,
    pub local_version: u32,
}

/// Pending operation for journaling
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingOperation {
    pub id: String,
    pub operation_type: OperationType,
    pub key: String,
    pub data: Option<MemData>,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub status: OperationStatus,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum OperationType {
    Write,
    Delete,
    Sync,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum OperationStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
    RolledBack,
}

/// Query system for filtering memory data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Query {
    pub filter: Option<Filter>,
    pub sort_by: Option<SortBy>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Filter {
    ByType(String),
    ByDevice(String),
    ByTimestampRange {
        from: chrono::DateTime<chrono::Utc>,
        to: chrono::DateTime<chrono::Utc>,
    },
    ByMetadata {
        key: String,
        value: serde_json::Value,
    },
    And(Box<Filter>, Box<Filter>),
    Or(Box<Filter>, Box<Filter>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum SortBy {
    CreatedAt(Direction),
    UpdatedAt(Direction),
    Key,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Direction {
    Ascending,
    Descending,
}

/// Interaction record for audit trail
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Interaction {
    pub id: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub task_id: String,
    pub step_id: Option<String>,
    pub agent: String,
    pub interaction_type: String,
    pub data: serde_json::Value,
    pub checksum: String,
    pub device_id: String,
    pub synced: bool,
}

/// Workflow context snapshot
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextSnapshot {
    pub task_id: String,
    pub snapshot_id: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub task_state: serde_json::Value,
    pub step_state: serde_json::Value,
    pub agent_outputs: serde_json::Value,
    pub metadata: Option<serde_json::Value>,
    pub device_id: String,
}

/// Helper functions
fn compute_checksum(data: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(data.as_bytes());
    hex::encode(hasher.finalize())
}

fn get_device_id() -> String {
    // Generate a persistent device ID
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    
    let mut hasher = DefaultHasher::new();
    std::env::var("HOSTNAME")
        .unwrap_or_else(|_| "unknown".to_string())
        .hash(&mut hasher);
    std::env::var("USER")
        .unwrap_or_else(|_| "user".to_string())
        .hash(&mut hasher);
    
    format!("{:x}", hasher.finish())
}
