# ai-flow Workflow Controller

A workflow orchestration system for multi-agent AI development with full audit trails and approval gates.

## Features

- **Durable SQLite Ledger** - Append-only event log for complete auditability
- **Multi-Agent Orchestration** - Coordinate Kiro (planner), Kilo (builder), and OpenCode (reviewer)
- **State Machine** - Enforce task lifecycle: proposed → planned → running → completed
- **Approval Gates** - User confirmation for dangerous operations
- **Evidence Preservation** - Track all agent inputs, outputs, and file changes
- **Git Integration** - Record diffs and commit references (coming soon)

## Installation

```bash
cd ai-flow
cargo build --release
```

The binary will be at `target/release/ai-flow`.

## Quick Start

```bash
# Start a new task
./target/release/ai-flow start --title "Add feature X" --description "Implement X with tests"

# Check status
./target/release/ai-flow status

# Show task details
./target/release/ai-flow show TASK-20260831-001

# View event history
./target/release/ai-flow history TASK-20260831-001

# Approve a pending action
./target/release/ai-flow approve TASK-20260831-001

# Reject a proposed change
./target/release/ai-flow reject TASK-20260831-001

# Pause a running task
./target/release/ai-flow pause TASK-20260831-001

# Resume a paused task
./target/release/ai-flow resume TASK-20260831-001

# Export task to Markdown
./target/release/ai-flow export TASK-20260831-001 --format markdown

# Export to JSON
./target/release/ai-flow export TASK-20260831-001 --format json
```

## Architecture

```
┌─────────────────────────────────────────────────────────────────┐
│                         ai-flow Controller                      │
│  - State machine (task/step transitions)                        │
│  - SQLite ledger (tasks, steps, events)                         │
│  - Approval gate enforcement                                    │
│  - Git integration (diffs, commits)                             │
└─────────────────────────────────────────────────────────────────┘
                            │
        ┌───────────────────┼───────────────────┐
        ▼                   ▼                   ▼
   ┌─────────┐         ┌─────────┐         ┌──────────┐
   │  Kiro   │         │  Kilo   │         │ OpenCode │
   │ Planner │         │Builder  │         │  Review  │
   │ (read)  │         │(write)  │         │ (read)   │
   └─────────┘         └─────────┘         └──────────┘
        │                   │                   │
        └───────────────────┼───────────────────┘
                            ▼
                    ┌───────────────┐
                    │ SQLite Ledger │
                    │ (append-only) │
                    └───────────────┘
```

## Database Schema

### Tasks Table
- `id` - Unique task ID (TASK-YYYYMMDD-NNN)
- `title` - Task title
- `description` - Optional description
- `status` - Current status (proposed, planned, running, etc.)
- `created_at`, `updated_at` - Timestamps
- `created_by` - User who created the task
- `repository`, `branch` - Git context
- `parent_task_id` - For subtasks
- `current_step_id` - Current executing step

### Steps Table
- `id` - Step ID (STEP-NNN)
- `task_id` - Parent task
- `sequence` - Step order
- `title`, `description` - Step details
- `status` - Step status
- `assigned_agent` - Kiro, Kilo, or OpenCode
- `started_at`, `completed_at` - Execution times
- `approval_required` - Whether user approval is needed
- `result` - Step outcome

### Events Table (Append-Only)
- `id` - Auto-increment ID
- `task_id`, `step_id` - Related task/step
- `timestamp` - When the event occurred
- `actor_type`, `actor_id` - Who performed the action
- `event_type` - Type of event (task.created, agent.started, etc.)
- `input_ref`, `output_ref` - References to artifacts
- `summary` - Human-readable summary
- `metadata_json` - Additional structured data

## Agent Roles

| Agent | Purpose | Can Modify | Input | Output |
|-------|---------|------------|-------|--------|
| **Kiro** | Analysis & Planning | ❌ | Task request, repo context | Proposed plan, acceptance criteria |
| **Kilo** | Implementation | ✅ | Plan, files | File changes, commit references |
| **OpenCode** | Review & Validation | ❌ | Changes, tests | Pass/fail, diagnostics, alternatives |

## Approval Gates

The system requires approval for:
- Changing the task plan
- Deleting files
- Installing packages
- Running privileged commands
- Network access
- Pushing or merging Git changes
- Declaring the task complete

The system allows automatic execution for:
- Reading files
- Running configured tests
- Formatting
- Creating temporary logs
- Updating workflow metadata

## Event Types

- `task.created` - New task created
- `plan.proposed` - Agent proposed a plan
- `plan.approved` - User approved the plan
- `agent.started` - Agent began execution
- `agent.message` - Agent output
- `file.read` - File was read
- `file.changed` - File was modified
- `command.started` - Command execution began
- `command.completed` - Command finished
- `test.started`, `test.passed`, `test.failed` - Test execution
- `approval.requested` - User approval needed
- `approval.granted` - User approved action
- `step.completed` - Step finished
- `task.paused` - Task paused
- `task.completed` - Task finished

## Configuration

The workflow database is stored at:
- Linux: `~/.local/share/ai-flow/workflow.db`
- macOS: `~/Library/Application Support/ai-flow/workflow.db`
- Windows: `%APPDATA%\ai-flow\workflow.db`

## Development

```bash
# Build
cargo build

# Run tests
cargo test

# Run with logging
RUST_LOG=debug cargo run -- start --title "Test"

# Format code
cargo fmt

# Lint
cargo clippy
```

## License

MIT License - See LICENSE file

## Credits

Based on the workflow orchestration specification in SPEC.md.
