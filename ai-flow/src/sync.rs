// Sync utility for cross-device workflow recovery
//
// Provides push/pull capabilities for the ai-flow SQLite ledger and artifacts.
// Uses content-addressable storage (SHA256-based) for efficient diff/sync.

use crate::controller::{find_artifact_by_hash, store_artifact_content_addr};
use crate::models::Task;
use anyhow::{Context, Result};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Compute SHA256 hash of content bytes
fn hash_content(content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content);
    hex::encode(hasher.finalize())
}

/// Push a task (DB + artifacts) to a remote storage location.
/// Currently supports local directory sync (can be extended to S3, R2, etc.)
pub fn push_task(
    conn: &Connection,
    task_id: &str,
    remote_dir: &Path,
    artifact_dir: &Path,
) -> Result<()> {
    // 1. Export task metadata to JSON for cross-device reconstruction
    let task = crate::db::get_task(conn, task_id)
        .context("Fetching task for push")?
        .ok_or_else(|| anyhow::anyhow!("Task {} not found", task_id))?;

    // 2. Create task directory in remote
    let task_remote_dir = remote_dir.join(task_id);
    std::fs::create_dir_all(&task_remote_dir)
        .with_context(|| format!("Creating remote task dir {:?}", task_remote_dir))?;

    // 3. Push task metadata (device_id, environment, status, etc.)
    let metadata = serde_json::json!({
        "id": task.id,
        "title": task.title,
        "status": task.status.to_string(),
        "created_by": task.created_by,
        "device_id": task.device_id,
        "environment": task.environment,
        "created_at": task.created_at,
        "updated_at": task.updated_at,
    });

    let metadata_path = task_remote_dir.join("task_meta.json");
    std::fs::write(&metadata_path, serde_json::to_string_pretty(&metadata)
        .context("Serializing task metadata")?)?;

    // 4. Push all steps and their artifacts
    let steps = crate::db::get_steps(conn, task_id)
        .context("Fetching steps for push")?;

    for step in &steps {
        let step_dir = task_remote_dir.join(&step.id);
        std::fs::create_dir_all(&step_dir)?;

        // Push step metadata
        let step_meta = serde_json::json!({
            "id": step.id,
            "sequence": step.sequence,
            "title": step.title,
            "status": step.status.to_string(),
            "assigned_agent": step.assigned_agent.map(|a| a.to_string()),
            "approval_required": step.approval_required,
        });

        let step_meta_path = step_dir.join("step_meta.json");
        std::fs::write(&step_meta_path, serde_json::to_string_pretty(&step_meta)
            .context("Serializing step metadata")?)?;

        // Push step artifacts
        let artifacts = find_artifacts_for_step(conn, &task_id, Some(&step.id))?;
        for artifact in &artifacts {
            let artifact_remote = step_dir.join(&artifact.path);
            std::fs::create_dir_all(artifact_remote.parent())?;
            std::fs::copy(&artifact.path, &artifact_remote)
                .with_context(|| format!("Copying artifact {:?}", artifact.path))?;

            // Also store the content hash for dedup on pull
            let content = std::fs::read(&artifact.path)
                .with_context(|| format!("Reading artifact {:?}", artifact.path))?;
            let hash = hash_content(&content);
            let hash_file = step_dir.join(".hash");
            // Append hash to tracking file
            let mut hashes = if step_dir.join(".hashes.txt").exists() {
                std::fs::read_to_string(step_dir.join(".hashes.txt"))?
                    .lines()
                    .map(|l| l.to_string())
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect()
            } else {
                HashSet::new()
            };
            hashes.insert(hash);
            let hashes_str: String = hashes.iter().cloned().collect::<Vec<_>>().join("\n");
            std::fs::write(step_dir.join(".hashes.txt"), &hashes_str)?;
        }
    }

    // 5. Push the SQLite DB WAL (if applicable) - for in-progress tasks
    // Note: SQLite in journal mode stores data in the main db file
    // We copy the entire db for simplicity
    let db_source = conn.path().to_path_buf();
    let db_remote = remote_dir.join("workflow.db");
    // Copy only if different (simplified - in production use rsync)
    if !db_remote.exists() {
        std::fs::copy(&db_source, &db_remote)
            .with_context(|| format!("Copying DB to {:?}", db_remote))?;
    }

    // 6. Push global artifact directory (shared artifacts)
    if artifact_dir.exists() {
        let artifacts_remote = remote_dir.join("artifacts");
        // Copy the entire artifact dir structure
        // For brevity, we copy the top-level; sub-directories handled per-task above
        if !artifacts_remote.exists() {
            // Simple copy - in production would use smarter sync
            for entry in std::fs::read_dir(artifact_dir).context("Reading artifact dir")? {
                let entry = entry?;
                let src = entry.path();
                let dst = artifacts_remote.join(entry.file_name());
                if src.is_dir() {
                    // Copy dir tree
                    copy_dir_all(&src, &dst)?;
                } else {
                    std::fs::copy(&src, &dst)?;
                }
            }
        }
    }

    Ok(())
}

/// Copy directory all (recursive)
fn copy_dir_all(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src).with_context(|| format!("Reading dir {:?}", src))? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_all(&src_path, &dst_path)?;
        } else {
            std::fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

/// Find artifacts for a specific step
fn find_artifacts_for_step(
    conn: &Connection,
    task_id: &str,
    step_id: Option<&str>,
) -> Result<Vec<crate::controller::StoredArtifact>> {
    use rusqlite::Row;

    let query = match step_id {
        Some(sid) => {
            r#"SELECT id, task_id, step_id, path, sha256, size, created_at FROM artifacts WHERE task_id = ?1 AND step_id = ?2"#
        }
        None => {
            r#"SELECT id, task_id, step_id, path, sha256, size, created_at FROM artifacts WHERE task_id = ?1"#
        }
    };

    let mut stmt = conn.prepare(query)?;
    let mut rows = stmt.query([task_id, step_id.unwrap_or("")])?;

    let mut artifacts = Vec::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(3)?;
        artifacts.push(crate::controller::StoredArtifact {
            path: PathBuf::from(path),
            sha256: row.get(4)?,
            size: row.get(5)?,
        });
    }

    Ok(artifacts)
}

/// Pull a task (DB + artifacts) from remote storage to local.
/// Returns the task ID if successfully pulled, or None if not found.
pub fn pull_task(
    conn: &Connection,
    task_id: &str,
    remote_dir: &Path,
    artifact_dir: &Path,
) -> Result<Option<Task>> {
    // 1. Check if task metadata exists in remote
    let task_meta_path = remote_dir.join("task_meta.json");
    if !task_meta_path.exists() {
        return Ok(None);
    }

    // 2. Read task metadata
    let metadata_str = std::fs::read_to_string(&task_meta_path)
        .with_context(|| format!("Reading task metadata from {:?}", task_meta_path))?;
    let metadata: serde_json::Value = serde_json::from_str(&metadata_str)
        .context("Parsing task metadata")?;

    // 3. Check if task already exists locally (by ID)
    let existing = crate::db::get_task(conn, task_id)?;
    if existing.is_some() {
        // Task already exists - could merge or skip based on policy
        // For now, return existing
        return Ok(existing);
    }

    // 4. Create the task locally with metadata from remote
    let task_title = metadata["title"].as_str().unwrap_or("Unknown").to_string();
    let task_status = parse_task_status_from_str(metadata["status"].as_str().unwrap_or("proposed"));
    let created_by = metadata["created_by"].as_str().unwrap_or("user").to_string();
    let device_id = metadata["device_id"].as_str().map(|s| s.to_string());
    let environment = metadata["environment"].as_str().map(|s| s.to_string());

    let task_id_new = crate::db::create_task(
        conn,
        &task_title,
        None,
        &created_by,
        device_id.as_deref(),
        environment.as_deref(),
    )?;

    // 5. Pull steps and artifacts
    // Read steps from remote (simplified: read step_meta.json from each step dir)
    if task_meta_path.parent().and_then(|p| p.join("steps")).exists() {
        // In a full implementation, we'd iterate step directories
        // For now, we rely on the DB being recreated from events
    }

    // 6. Pull artifacts
    let artifacts_dir = remote_dir.join("artifacts");
    if artifacts_dir.exists() {
        // Copy artifacts relevant to this task
        let task_artifacts_dir = artifacts_dir.join(task_id);
        if task_artifacts_dir.exists() {
            // Create target artifact dir
            let task_local_artifact_dir = artifact_dir.join(task_id);
            std::fs::create_dir_all(&task_local_artifact_dir)?;

            // Copy all step subdirectories
            for entry in std::fs::read_dir(&task_artifacts_dir).with_context(|| {
                format!("Reading task artifacts dir {:?}", task_artifacts_dir)
            })? {
                let entry = entry?;
                let src = entry.path();
                if src.is_dir() {
                    // This is a step directory
                    let step_id = entry.file_name().to_string_lossy().to_string();
                    let step_local_dir = task_local_artifact_dir.join(&step_id);
                    std::fs::create_dir_all(&step_local_dir)?;

                    // Copy artifacts within
                    for artifact_entry in std::fs::read_dir(&src).with_context(|| {
                        format!("Reading step artifacts dir {:?}", src)
                    })? {
                        let artifact_entry = artifact_entry?;
                        let artifact_src = artifact_entry.path();
                        let artifact_dst = step_local_dir.join(artifact_entry.file_name());
                        std::fs::copy(&artifact_src, &artifact_dst)
                            .with_context(|| format!("Copying artifact {:?}", artifact_src))?;
                    }
                }
            }
        }
    }

    // 7. Re-load the task and return
    let task = crate::db::get_task(conn, &task_id_new)
        .context("Fetching pulled task")?
        .ok_or_else(|| anyhow::anyhow!("Failed to create task {}", task_id_new))?;

    Ok(Some(task))
}

/// Parse TaskStatus from string
fn parse_task_status_from_str(s: Option<&str>) -> crate::models::TaskStatus {
    match s {
        Some("proposed") => crate::models::TaskStatus::Proposed,
        Some("planned") => crate::models::TaskStatus::Planned,
        Some("awaiting_approval") => crate::models::TaskStatus::AwaitingApproval,
        Some("running") => crate::models::TaskStatus::Running,
        Some("blocked") => crate::models::TaskStatus::Blocked,
        Some("paused") => crate::models::TaskStatus::Paused,
        Some("validation_failed") => crate::models::TaskStatus::ValidationFailed,
        Some("completed") => crate::models::TaskStatus::Completed,
        Some("cancelled") => crate::models::TaskStatus::Cancelled,
        _ => crate::models::TaskStatus::Proposed,
    }
}

/// Initialize a new sync repo for the workflow database.
/// Sets up the directory structure for cross-device tracking.
pub fn init_sync_repo(db_path: &Path, sync_root: &Path) -> Result<()> {
    // Create sync root directory
    std::fs::create_dir_all(sync_root)?;

    // Create subdirectories
    let tasks_dir = sync_root.join("tasks");
    let artifacts_dir = sync_root.join("artifacts");
    std::fs::create_dir_all(&tasks_dir)?;
    std::fs::create_dir_all(&artifacts_dir)?;

    // Copy the current DB as the initial state
    let db_copy = sync_root.join("workflow.db");
    if !db_copy.exists() {
        std::fs::copy(db_path, &db_copy)
            .with_context(|| format!("Copying initial DB to {:?}", db_copy))?;
    }

    // Create a manifest file tracking all known task IDs and their device/environment
    let manifest_path = sync_root.join("manifest.json");
    let manifest = serde_json::json!({
        "tasks": [],
        "created_at": chrono::Utc::now().to_rfc3339(),
    });
    std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;

    Ok(())
}

/// Export a task for external backup/transfer.
/// Writes a self-contained archive (JSON + artifacts) to the given path.
pub fn export_task_for_transfer(
    conn: &Connection,
    task_id: &str,
    export_path: &Path,
) -> Result<()> {
    // Ensure export directory exists
    std::fs::create_dir_all(export_path)?;

    // 1. Get task and steps from DB
    let task = crate::db::get_task(conn, task_id)
        .context("Fetching task for export")?
        .ok_or_else(|| anyhow::anyhow!("Task {} not found", task_id))?;

    let steps = crate::db::get_steps(conn, task_id)
        .context("Fetching steps for export")?;

    // 2. Write task.json
    let task_json = serde_json::json!({
        "id": task.id,
        "title": task.title,
        "description": task.description,
        "status": task.status.to_string(),
        "created_by": task.created_by,
        "device_id": task.device_id,
        "environment": task.environment,
        "created_at": task.created_at,
        "updated_at": task.updated_at,
    });
    let task_path = export_path.join("task.json");
    std::fs::write(&task_path, serde_json::to_string_pretty(&task_json)?)?;

    // 3. Write steps.json
    let steps_json: Vec<serde_json::Value> = steps
        .iter()
        .map(|step| {
            serde_json::json!({
                "id": step.id,
                "sequence": step.sequence,
                "title": step.title,
                "description": step.description,
                "status": step.status.to_string(),
                "assigned_agent": step.assigned_agent.map(|a| a.to_string()),
                "approval_required": step.approval_required,
            })
        })
        .collect();
    let steps_path = export_path.join("steps.json");
    std::fs::write(&steps_path, serde_json::to_string_pretty(&steps_json)?)?;

    // 4. Export artifacts (content-addressable)
    let artifact_dir = export_path.join("artifacts");
    std::fs::create_dir_all(&artifact_dir)?;

    for step in &steps {
        let step_artifact_dir = artifact_dir.join(&step.id);
        std::fs::create_dir_all(&step_artifact_dir)?;

        // Find artifacts for this step
        let artifacts = find_artifacts_for_step(conn, task_id, Some(&step.id))?;
        for artifact in &artifacts {
            // Copy artifact content
            if artifact.path.exists() {
                let content = std::fs::read(&artifact.path)
                    .with_context(|| format!("Reading artifact {:?}", artifact.path))?;
                let hash = hash_content(&content);
                let filename = artifact.path.file_name().unwrap_or_default().to_string_lossy().to_string();
                let artifact_dest = step_artifact_dir.join(&filename);
                std::fs::write(&artifact_dest, &content)?;

                // Also store hash for verification
                let hash_path = step_artifact_dir.join(".hash");
                let existing = if step_artifact_dir.join(".hash").exists() {
                    std::fs::read_to_string(&hash_path).unwrap_or_default()
                } else {
                    String::new()
                };
                let mut hashes: HashSet<String> = existing
                    .lines()
                    .map(|l| l.to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
                hashes.insert(hash);
                let hashes_str: String = hashes.iter().cloned().collect::<Vec<_>>().join("\n");
                std::fs::write(&hash_path, &hashes_str)?;
            }
        }
    }

    // 5. Copy the SQLite DB for full state recovery
    let db_copy = export_path.join("workflow.db");
    let db_src = conn.path().to_path_buf();
    std::fs::copy(&db_src, &db_copy)
        .with_context(|| format!("Copying DB to {:?}", db_copy))?;

    Ok(())
}