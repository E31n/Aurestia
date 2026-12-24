---
name: tri
description: Coordinate model-agnostic multi-agent development using TRI (.tri/config.json, .tri/agents.json, atomic Git reservations, and native T3 delegation).
---

# TRI Orchestration Skill

Use this skill when the user invokes `/tri` or `$tri`, or asks for coordinated multi-agent development in a TRI-initialized repository.

## Step 1 — Session Initialization (New Provider Session Only)

1. Read `.tri/config.json`, `.tri/agents.json`, and `.tri/resources.json`.
2. Inspect current status via `tri agents list --json` and `tri doctor --json`.
3. If `.tri/agents.json` is unapproved or contains `null` mappings, run `tri configure` interactively with the maintainer before delegating any work.
4. For a new top-level provider session (including after `/clear` or provider restart), show the approved environment/role mappings and ask the maintainer to confirm:
   - Retain existing configuration
   - Update configuration (show diff and require approval before persisting)
   - Disable selected environments temporarily
   - Use local execution only
   - Cancel initialization
5. Record the session confirmation and pinned snapshot:
   `tri session start --action <choice> --json`

Do **not** re-prompt on ordinary follow-up messages in the same session.
Child agents delegated by this session must inherit the parent's pinned snapshot and must **not** ask independently.

## Step 2 — Choose Appropriate Path

- **Small task:** Handle directly with minimal agents; still respect protected paths and run configured validation commands.
- **Coordinated feature:** Proceed to Step 3.

## Step 3 — Distributed Coordination

1. Atomically reserve the feature:
   `tri claim --kind feature --id <feature-id> --owner <owner> --env <env> --resources <paths...> --json`
2. Freeze shared contracts and decompose work into independent tasks with non-overlapping resources.
3. For each task, atomically claim resources before editing:
   `tri claim --kind task --id <task-id> --feature <feature-id> --owner <owner> --env <env> --resources <paths...> --json`
4. Delegate tasks using native T3 `delegate_task` with exact `providerInstanceId`, `model`, and `options` resolved from the pinned session snapshot in `.tri/.local/session.json`.
   - Use `isolation: "worktree"` for concurrent code edits.
   - Never hardcode model names or substitute unavailable models silently.
   - Never pass remote execution requests to environments without `remoteExecutionAllowed: true`.
5. Run independent cross-reviews; have original authors resolve findings.
6. Validate configuration, ownership, and file boundaries:
   `tri validate --base <base> --head HEAD --task <task-id> --token <token> --json`
   Run project test/build/lint commands from `.tri/config.json`.
7. Present results for human merge approval.
8. Release completed reservations:
   `tri release --kind task --id <task-id> --token <token> --json`
   `tri release --kind feature --id <feature-id> --token <token> --json`

## Safety Rules

- Never store credentials, tokens, or secrets in `.tri/agents.json`.
- Never treat network errors as successful reservations.
- Never automatically steal stale reservations; require explicit `tri transfer --approved-by <maintainer>`.
- Never modify another developer's subscription policy or launch unauthorized remote paid-agent runs.
