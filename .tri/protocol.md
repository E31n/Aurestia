# TRI Coordination Protocol

This document defines the model-agnostic distributed development lifecycle for this repository.

## 1. Roles (dynamic, never hardcoded)

Roles are mapped to concrete provider instances and models in `.tri/agents.json`:

- **coordinator**: Architecture planning, contract freezing, task graph decomposition, and delegation.
- **primary**: Complex implementation and deep code review.
- **secondary**: Smaller tasks, tests, documentation, and routine fixes.
- **reviewer** *(optional)*: Independent cross-review.
- **tester** *(optional)*: Test generation and verification.
- **specialist** *(optional)*: Domain expertise (security, performance, etc.).
- **integration** *(optional)*: Integration checks and final verification.

Multiple agents may be assigned to any role. Environments may be added, removed, or temporarily disabled without modifying this protocol.

## 2. Session initialization and snapshot pinning

- Every new top-level provider session (including after `/clear` or a provider restart) validates `.tri/agents.json` and confirms whether role mappings remain unchanged.
- Ordinary follow-up messages in the same session do **not** re-prompt.
- Each feature/workflow run pins the approved `registryRevision`, `registryHash`, and resolved model mappings. If `.tri/agents.json` changes mid-run, active runs keep their pinned snapshot and never silently switch models.
- Delegated child workers inherit the parent's pinned snapshot and do not ask for confirmation.

> **Limitation note:** T3 Code's `t3.json` does not currently provide a universal provider-session-start hook. Ordinary chat sessions rely on startup instructions (`AGENTS.md` / `CLAUDE.md`), while durable TRI workflows enforce confirmation deterministically through an `ask(...)` approval gate.

## 3. Small task path

For small, isolated changes touching a single component, use the minimum necessary agents (often just the current session without spawning remote agents). Still respect protected paths and run repository validation before merging.

## 4. Coordinated feature lifecycle

1. **Initiate & reserve feature**
   Run `tri claim --kind feature --id <feature-id> --owner <user> --env <env> --resources <paths...> --json`.
   Exactly one lead coordinator holds the feature reservation (enforced by atomic CAS on the `tri/state` branch).
2. **Bounded architecture & contracts**
   Peer coordinators (when available and approved for remote execution) review the plan with evidence-based challenges. Freeze shared API/data contracts before parallel implementation.
3. **Dependency-aware task graph**
   Split work into independent tasks with non-overlapping resource paths/globs.
4. **Atomic task & resource reservations**
   For each task, claim all required resources atomically:
   `tri claim --kind task --id <task-id> --feature <feature-id> --owner <user> --env <env> --resources <paths...> --json`.
   Save the returned ownership `token` privately for the task run (do not commit tokens).
5. **Isolated execution**
   Work in isolated Git worktrees. Delegate subtasks via native T3 `delegate_task` using exact `providerInstanceId`, `model`, and `options` from the pinned snapshot.
6. **Independent cross-review**
   Reviewers examine diffs and contracts independently. Original authors resolve findings. Escalate only significant architectural disagreements to maintainers.
7. **Deterministic validation**
   Verify ownership and changed-file scope:
   `tri validate --base <base-branch> --head HEAD --task <task-id> --token <token> --json`
   Run project build, test, and lint commands configured in `.tri/config.json`.
8. **Human merge approval & release**
   Present summary, validation results, and diff for human merge approval. After merge or authorized completion, release reservations:
   `tri release --kind task --id <task-id> --token <token> --json`.

## 5. Ownership transfer & offline recovery

- Connection failures are **never** treated as successful reservations.
- Stale reservations are **never** automatically stolen.
- Reassign ownership only via explicit maintainer-approved transfer:
  `tri transfer --kind task --id <task-id> --token <old-token> --to-owner <owner> --to-env <env> --approved-by <maintainer> --reason <reason> --json`.
