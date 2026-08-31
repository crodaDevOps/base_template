# OpenCode Task List: User Experience, Approval Flow, and Retro UI

This workstream owns the interaction layer: the human-facing workflow, interface design, and approval experience. It should be designed around the backend ledger being available, but it can begin in parallel if the backend contracts are clear.

## Objective
Create the user-facing workflow system that feels like a task manager with an audit trail, not a shell-only control panel.

## Scope
- User commands and workflow UX
- Task approval flow
- Display of status/history/export summaries
- Retro-futuristic interface design language
- CLI and terminal UX for user interaction
- Integration points with the backend ledger

## Tasks

### 1. Define the user-facing workflow model
- Establish the command set: `start`, `status`, `list`, `show`, `approve`, `pause`, `resume`, `reject`, `history`, and `export`.
- Define how tasks present themselves to the user: IDs, summaries, steps, and status.
- Map the desired user story into explicit command behavior.

Acceptance criteria:
- All primary commands are listed and explained.
- Human-readable task lifecycle states are understood.
- Workflow UX is consistent with the system model.

### 2. Design the approval experience
- Create the prompts and screens for user approval before risky actions.
- Show the planned action, associated files, reason, and validation steps.
- Include a clear accept/reject flow and final rationale capture.

Acceptance criteria:
- Approval prompts are clear and actionable.
- Dangerous operations cannot proceed without approval.
- The user can understand what will happen before they approve.

### 3. Build the task status and summary outputs
- Design readable summaries for `status`, `show`, and `history`.
- Include per-step state, completion markers, actor names, and artifacts.
- Make history useful without requiring raw DB inspection.

Acceptance criteria:
- The CLI output is structured and easy to scan.
- Users can identify the current task state quickly.
- History entries explain what happened and by whom.

### 4. Implement command-line UX patterns
- Build the interface language around a small, auditable task workflow.
- Ensure output is concise but sufficiently informative.
- Support minimal and high-detail modes.

Acceptance criteria:
- Commands are easy to use in a terminal environment.
- Output is human readable without unnecessary noise.
- Common actions are discoverable from the help text.

### 5. Create the retro-futuristic interface concept
- Define the visual design language: dark workspace, glowing cyan/amber accents, spatial layout, text-first UI, low-noise panels.
- Present the workflow as a room-like system rather than a dense dashboard.
- Use typography, motion, and emphasis to convey hierarchy without clutter.

Acceptance criteria:
- The aesthetic direction is documented as a coherent system.
- The design prioritizes clarity and breathing room over dense panels.
- The interface feels intentionally “retro-futuristic” rather than generic.

### 6. Design the control-room style state panels
- Build the concept for status panels showing active tasks, validation progress, approvals, blockers, and completions.
- Represent active work as structured information zones rather than raw logs.
- Avoid overloading the user with unnecessary data.

Acceptance criteria:
- The interface differentiates task state from raw logs.
- It shows key blockers, next actions, and progress clearly.
- The user can navigate task state without reading full event streams.

### 7. Add export and audit rendering
- Support exporting task records to Markdown and JSON.
- Make the export readable for humans and structured for machines.
- Include the key evidence and chronological actions in exported output.

Acceptance criteria:
- Exports preserve task context and evidence.
- Human-readable exports are organized and easy to review.
- Structured exports can be used by downstream tools.

### 8. Connect the UI to backend workflow contracts
- Define the expected contract between controller logic and the interface layer.
- Ensure the UI can render task, step, and event data from the ledger.
- Allow the UI to surface errors and blocked states clearly.

Acceptance criteria:
- Interface behavior depends on stable task and event data.
- The UI can show status from the ledger without custom logic hacks.
- The design remains consistent even when tasks are blocked or paused.

### 9. Add workflow polish for real users
- Create a friendly “main interface” command path that reduces friction.
- Make help text, default outputs, and status displays useful for first-time users.
- Add narrative summaries for completed workflows.

Acceptance criteria:
- The workflow feels approachable to non-technical users.
- The default UI explains what happened and what’s next.
- Final summaries are readable and useful for review.

### 10. End-to-end UX validation
- Walk through a full task lifecycle from `start` to completion.
- Verify the approval flow, status output, history, and export output all align with the backend records.
- Confirm the visual/UX language is consistent.

Acceptance criteria:
- Full workflow can be followed by a human without raw DB access.
- UX matches the generated ledger events and task state.
- The system is understandable from both the command line and the design concept.

## Deliverables
- Command specification and user story mapping
- Approval gate UX and prompts
- Summary/history rendering
- Retro-futuristic interface design guidance
- Export and narrative completion views
- Integration contract with the workflow ledger

## Dependencies
This workstream depends on the workflow database and state model, but it can be developed in parallel once the core task/event contracts are agreed upon.
