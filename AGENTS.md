# ai-flow Workflow Controller Overview

## Repository Structure

- **Root**: Bare template for agentic AI support from Kiro-cli, Kilo, and OpenCode
- **ai-flow**: Rust-based workflow controller with SQLite ledger and multi-agent orchestration

## AI-Agent Architecture

Three agents collaborate in a workflow:
- **Kiro** (Planner): Analyses tasks and creates step plans, read-only
- **Kilo** (Builder): Implements steps and modifies repository files
- **OpenCode** (Reviewer): Validates changes and ensures quality

Each step may require explicit user approval for:
- Changing task plans
- Deleting files
- Installing packages
- Running privileged commands
- Network access
- Git pushes or merges
- Task completion declarations

## Core Commands

### Workflow Control
- `ai-flow start <title>`: Create task and begin workflow (auto-approve with `--auto`)
- `ai-flow status [limit]`: List recent tasks with step progress (default 10)
- `ai-flow show <task_id>`: Detailed task view with step plan and status
- `ai-flow pause <task_id> [reason]`: Pause running task (requires CLI approval)
- `ai-flow resume <task_id> [--auto]`: Resume paused task (auto-approve with flag)
- `ai-flow approve <task_id> [note]`: Approve awaiting step (interactively)
- `ai-flow reject <task_id> --reason <reason>`: Reject awaiting step
- `ai-flow history <task_id>`: Show event log for task
- `ai-flow export <task_id> [--format json|markdown] [--output file]`: Export task data

### Local Development
- `cd ai-flow && cargo build --release`: Build with optimizations
- `cargo run -- start --title "Test" -- RUST_LOG=debug`: Run with logging
- `cargo test`: Run test suite
- `cargo fmt`: Format code
- `cargo clippy`: Lint and check

## Database Schema

The ledger is SQLite-based at `~/.local/share/ai-flow/workflow.db` (Linux) with:
- **tasks**: Task lifecycle with status (proposed→planned→awaiting_approval→running→completed)
- **steps**: Individual workflow steps with agent assignment and approval flags
- **events**: Append-only event log recording all actions with actor identities
- **artifacts**: Stored evidence (prompts, outputs, logs) with SHA256 checksums

## Important Constraints

- Approval gates are required for destructive actions by default
- Tasks follow Ralph-style loop: read → approve → execute → validate → record
- State transitions are strictly enforced (e.g., proposed cannot directly become completed)
- Every action must produce an event for auditability
- Event actors follow format: `actor:type` (e.g., `agent:kilo`, `user:bondrake`, `controller:ai-flow`)

## Development Setup

1. Navigate to `ai-flow` directory
2. Run `cargo build --release` to compile with optimizations
3. Generated binary at `target/release/ai-flow`

## Testing

Run tests from `ai-flow` directory:
- `cargo test`: Execute all unit and integration tests
- Tests validate state transitions, approval gates, artifact storage, and full workflow
- Look for `test/` module in `ai-flow/src/controller.rs` and `ai-flow/src/main.rs`

## Agent Task Dependencies

- **KiloCode**: Build the backend logic first (tasks, steps, events, agent permissions)
- **OpenCode**: Design the UX layer after backend contracts are stable
- Both should complete before final interface polish

## Critical Delivery Items

1. Durable SQLite ledger with append-only event logging
2. Task lifecycle state machine with validation gates
3. Artifact and evidence storage system
4. Agent permission model and approval enforcement
5. Core controller commands (start/status/show/history/approve/reject/pause/resume/export)
6. End-to-end workflow validation