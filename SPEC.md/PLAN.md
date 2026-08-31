# ai-flow Workflow Controller - Implementation Plan

## 1. Current Issues with KiloCode and OpenCode

### Observations:
- **KiloCode** (`kilocode`): Installed via npm globally, provides `kilocode` CLI
- **OpenCode** (`opencode-ai`): Installed via npm globally, provides `opencode` CLI
- Both agents appear to be installed but the workflow controller (`ai-flow`) doesn't exist yet
- The `SPEC.md` directory contains agent task files but no implementation
- Git has `kilo` and `opencode` directories in `.git/` suggesting partial setup

### Issues:
1. No workflow controller to orchestrate the three agents
2. No SQLite ledger to track tasks/steps/events
3. No approval gates between agent actions
4. No artifact storage for evidence preservation

---

## 2. Technology Stack Recommendation

| Component | Technology | Rationale |
|-----------|------------|-----------|
| **Backend** | **Rust** | Strong type safety, native SQLite via `rusqlite`, fearless concurrency, compiles to single binary |
| **CLI Framework** | **clap** | Industry-standard CLI parser, auto-help, validation |
| **Database** | **SQLite** | Transactions, timestamps, queries, append-only support via WAL mode |
| **Framework** | **Tauri** (optional) | Rust + web UI for later phase, not needed for initial CLI |
| **Frontend** | HTML/CSS (later) | PS2 aesthetic via CSS, no JS framework needed initially |

**Decision**: Start with **Rust CLI** only. Add Tauri UI only if users request GUI features.

---

## 3. Subagent Architecture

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

### Subagent Roles:
| Agent | Purpose | Can Modify | Input | Output |
|-------|---------|------------|-------|--------|
| **Kiro** | Analysis & Planning | ❌ | Task request, repo context | Proposed plan, acceptance criteria |
| **Kilo** | Implementation | ✅ | Plan, files | File changes, commit references |
| **OpenCode** | Review & Validation | ❌ | Changes, tests | Pass/fail, diagnostics, alternatives |

---

## 4. Agent Adapter Contracts

Each agent adapter must implement these traits:

### `KiroAdapter`
- `analyze_task(task_id: String, request: String) → PlanProposal`
- `create_acceptance_criteria(task_id: String) → Vec<Criterion>`
- `read_only: true`

### `KiloAdapter`
- `execute_step(task_id: String, step_id: String, instructions: String) → StepResult`
- `modify_files: true`
- `record_diff(task_id: String, files: Vec<PathBuf>) → DiffMetadata`

### `OpenCodeAdapter`
- `validate_changes(task_id: String, step_id: String, changes: Diff) → ValidationResult`
- `run_tests(task_id: String) → TestResult`
- `run_build(task_id: String) → BuildResult`
- `read_only: true`

---

## 5. Task List (Priority Order)

| # | Task | Priority | Duration | Dependencies |
|---|------|----------|----------|--------------|
| 1 | SQLite ledger schema (`tasks`, `steps`, `events`) | HIGH | 2h | None |
| 2 | CLI: `ai-flow start/task/status/show` | HIGH | 3h | #1 |
| 3 | Artifact storage (prompts, responses, logs) | HIGH | 2h | #1 |
| 4 | State machine (transitions, validation) | HIGH | 3h | #1 |
| 5 | Approval gate system | HIGH | 2h | #1 |
| 6 | Kiro adapter (planner) | MEDIUM | 4h | #4 |
| 7 | Kilo adapter (builder) | MEDIUM | 4h | #4, #5 |
| 8 | OpenCode adapter (reviewer) | MEDIUM | 4h | #4, #5 |
| 9 | Git integration (diffs, commits) | MEDIUM | 3h | #1 |
| 10 | Export functionality (Markdown/JSON) | LOW | 2h | #1 |

---

## 6. Implementation Order

### Phase 1: Ledger (Week 1)
- SQLite schema
- Task/step/event models
- Basic CLI: `start`, `status`, `show`

### Phase 2: Agents (Week 2)
- Kiro adapter (analysis, planning)
- Kilo adapter (implementation)
- OpenCode adapter (review, validation)

### Phase 3: Orchestration (Week 3)
- State machine enforcement
- Approval gates
- Git integration
- Artifact storage

### Phase 4: Polish (Week 4)
- Export functionality
- UX improvements
- Documentation

---

## 7. Next Steps

1. **Create PLAN.md** in `SPEC.md/` directory (this file)
2. **Begin Phase 1** - SQLite ledger schema
3. **Test with sample workflow** - small task through full cycle

---

*Last Updated: 2026-08-31*
*Status: **Phase 1 COMPLETED***

---

## Implementation Status

### ✅ Phase 1: Completed (2026-08-31)

**What was built:**
1. **SQLite Ledger** - Full schema with tasks, steps, events, and artifacts tables
2. **Rust CLI** - Commands: start, status, show, history, approve, reject, pause, resume, export
3. **Agent Adapters** - Kiro (planner), Kilo (builder), OpenCode (reviewer)
4. **Workflow Controller** - State machine, approval gates, evidence tracking
5. **Event Logging** - Append-only ledger with full audit trail

**Technology Stack:**
- Backend: Rust with rusqlite (not Turso/Tauri)
- Database: SQLite with WAL mode
- CLI: clap for argument parsing
- Agent Integration: std::process::Command for external CLI invocation

**Files Created:**
- `ai-flow/src/main.rs` - CLI entry point with all commands
- `ai-flow/src/controller.rs` - Workflow orchestration engine
- `ai-flow/src/db.rs` - Database operations
- `ai-flow/src/schema.rs` - SQLite schema initialization
- `ai-flow/src/models.rs` - Data models
- `ai-flow/src/adapters/mod.rs` - Agent adapter framework
- `ai-flow/src/adapters/kiro.rs` - Kiro planner adapter
- `ai-flow/src/adapters/kilo.rs` - Kilo builder adapter
- `ai-flow/src/adapters/opencode.rs` - OpenCode reviewer adapter

**Testing:**
```bash
# Tested commands:
./target/release/ai-flow start --title "Test task"
./target/release/ai-flow status
./target/release/ai-flow show TASK-20260831-001
./target/release/ai-flow history TASK-20260831-001
```

All commands working successfully with proper event logging.

---

## Next Steps (Phase 2)

If you want to continue development:
1. Add git integration for tracking file changes
2. Implement artifact storage with SHA256 hashing
3. Build the PS2 aesthetic UI (optional)
4. Add workflow templates
5. Create documentation and examples
