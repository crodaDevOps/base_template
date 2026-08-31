# KiloCode Task List: Core Workflow Engine and Ledger

This workstream owns the durable backend logic. It should be implemented first because the interface depends on a reliable workflow state model and artifact trail.

## Objective
Build the workflow controller and data model that makes a multi-agent AI process auditable, resumable, and safe.

## Scope
- SQLite-backed workflow ledger
- Task, step, and event model
- State machine for task lifecycle
- Evidence artifact storage
- Agent permission model
- Approval gates and validation checkpoints
- Minimal CLI plumbing needed for controller operations

## Tasks

### 1. Define the workflow data model
- Create the schema for `tasks`, `steps`, and `events` tables.
- Add the required fields for status, timestamps, actor, approval state, and metadata.
- Define status values and transitions.
- Decide how task IDs and step IDs are generated.

Acceptance criteria:
- Schema is documented and executable.
- Each table supports structured querying and append-only event logging.
- Task lifecycle states are explicit and enforceable.

### 2. Build the SQLite ledger and migrations
- Create the database file and directory structure.
- Add initialization scripts for the schema.
- Add migration support for future schema changes.
- Ensure the database is created in a stable workspace location.

Acceptance criteria:
- `workflow.db` is created automatically.
- Schema is versioned and reproducible.
- New task records can be inserted successfully.

### 3. Implement append-only event logging
- Log all task lifecycle events: created, approved, started, changed, failed, completed, paused, etc.
- Capture actor type, actor id, step id, metadata, and summary.
- Store exact command invocation and results for command-related events.

Acceptance criteria:
- Event entries are immutable in sequence.
- Every major action produces a durable event record.
- Event JSON contains enough metadata to reconstruct the decision trail.

### 4. Build task and step state transitions
- Implement a state machine for `proposed`, `planned`, `awaiting_approval`, `running`, `blocked`, `paused`, `completed`, and `cancelled`.
- Enforce prerequisite logic between task and step transitions.
- Prevent invalid transitions.

Acceptance criteria:
- Invalid state transitions fail cleanly.
- Tasks cannot be marked complete without required validations.
- Step status is tied to explicit completion rules.

### 5. Implement agent roles and permissions
- Model roles such as executor, planner, reviewer, and system actor.
- Track agent capabilities and restrictions.
- Require approval on destructive or high-risk operations.

Acceptance criteria:
- Each agent has a known capability set.
- Unsafe actions are blocked or require explicit approval.
- Permissions are auditable in `events`.

### 6. Add artifact and evidence storage
- Create a storage layout for prompts, outputs, logs, and diffs.
- Hash stored artifacts for tamper detection.
- Link task and step records to artifact paths.

Acceptance criteria:
- Prompt/response artifacts are stored on disk.
- Each artifact has an associated sha256 hash or equivalent integrity marker.
- Evidence can be linked back to the task and step that created it.

### 7. Integrate Git and working-tree tracking
- Record repository, branch, and working-tree context for each task.
- Capture file changes and diff metadata.
- Support commit or working-tree references when commits are not yet available.

Acceptance criteria:
- Every file-changing task records changed files and related step.
- Diff metadata is stored or linked for review.
- Repository context is tracked across task lifecycle events.

### 8. Add validation and completion gates
- Define required checks before a task may be marked complete.
- Support at least: tests, build, diff review, and approval gating.
- Mark task as `validation_failed` when required checks do not pass.

Acceptance criteria:
- A task cannot complete without satisfying configured checks.
- Validation failures are recorded with context and rationale.
- The state machine rejects completion without evidence.

### 9. Build the base controller commands
- `start`, `status`, `show`, `history`, and `pause/resume` should be backed by DB logic.
- These commands should read state from the ledger rather than ad-hoc files.
- Output readable summaries for human users.

Acceptance criteria:
- Controller commands return consistent summaries.
- Commands read a single source of truth from the database.
- The task status is queryable using simple CLI operations.

### 10. End-to-end verification
- Run a mini workflow from task creation through completion and validation.
- Verify task, step, and event records are produced for each stage.
- Confirm approval and failure paths work as expected.

Acceptance criteria:
- End-to-end flow successfully creates, updates, validates, and completes a task.
- Final task record contains authoritative evidence across the workflow.

## Deliverables
- SQLite schema and initialization scripts
- Task lifecycle state logic
- Event logging engine
- Artifact and diff tracking layer
- Approval gate enforcement
- Controller backend used by the UI layer

## Dependencies
This workstream should be completed before the final interface polish, but it does not need to wait for the retro design layer to be visually complete.
