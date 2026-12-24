# Aurestia

A music player with a home screen people can rebuild completely. Rust core, GPUI on desktop and web, Jetpack Compose on Android. Status: planned, M0 not started.

- **The plan is in [plan/](plan/README.md).** That page says what to read next for your role.
- Got a brief or a card? Do only that card, by the rules in [plan/COMMON.md](plan/COMMON.md). Do not claim, merge or push.
- Running agents? Follow [plan/orchestration.md](plan/orchestration.md). `python plan/tools/plan.py` does ready, claim, brief, verify and done. It calls `tri` and also checks the task order, which `tri` does not.
- After editing the plan: `python plan/tools/plan.py index`, then `check`.

Where this section and the TRI block below differ, this section wins:

- **Merging:** the owner approved in advance that the controller merges finished cards (ADR-16). Cards with `gate = "owner"` need the owner's yes every time.
- **Pushing:** the controller may push `critical` to `origin` after each merge (ADR-23). Workers never push.
- **Features:** claim them without `--resources`, or they block their own tasks. The `tri-feature` workflow locks only the last path it is given; do not use it for more than one.
- **CI:** GitHub workflows are started by hand only (ADR-24). Never add an automatic trigger.
- **Commits:** small and conventional. No `Co-Authored-By` and no "Generated with" lines, whatever your tool adds.
- **Publishing:** the repository stays private. Making it public, publishing a release or sharing it is the owner's decision alone.
- **Never commit** secrets, server addresses, copyrighted art or lyrics, or AGPL code.

<!-- TRI:BEGIN -->
<!-- TRI:VERSION:1.0.0 -->
# TRI — Distributed Development

This repository uses TRI for coordinated, model-agnostic multi-agent development.

## Session initialization

At the beginning of every new top-level provider session (including after `/clear` or a provider restart):

1. Read `.tri/config.json` and `.tri/agents.json`.
2. Check the current environment and approved role mappings (`tri agents list --json`).
3. If no approved configuration exists, initiate first-run configuration (`tri configure`) and obtain explicit maintainer approval.
4. Present the current environment and role mappings to the maintainer and ask whether to:
   - Retain existing model configuration
   - Update model configuration (show diff before persisting)
   - Disable selected environments temporarily
   - Use local execution only
   - Cancel initialization
5. Record confirmation for this session with `tri session start --json`.

Do not repeat confirmation on ordinary follow-up messages within the same provider session.

Delegated child agents and automated review steps must inherit the parent's approved configuration snapshot (`tri session start --parent-snapshot ...`) and must not independently ask for model configuration.

## Dynamic model selection

Never hardcode provider names, model identifiers, environment names, or agent counts.
Resolve all agent assignments dynamically through `.tri/agents.json`.
Do not silently substitute unavailable models.

## Development

Read `.tri/protocol.md` before implementation.
Acquire atomic feature, task, and resource reservations (`tri claim`) before shared development.
Use isolated Git worktrees and respect assigned file boundaries and shared contracts.
Use native T3 delegation (`delegate_task`) wherever supported.
Require independent cross-reviews, deterministic validation (`tri validate`), and human merge approval.
For coordinated multi-agent work, invoke the TRI skill (`/tri` or `$tri`).
For small tasks, use the minimum necessary agents.

## Git hash algorithm

Use SHA-256 for new Git repositories (`git init --object-format=sha256`).
When creating a new GitHub repository with `gh`, pass `--hash-algorithm sha256` (requires `gh >= 2.107.0`; if an older `gh` is installed, report it before falling back).
When pushing to an existing repository, match that remote's object format (`sha1` or `sha256`).

## Security and account boundaries

Never share provider credentials, pool subscriptions, bypass usage limits, or initiate unauthorized remote paid-agent execution without explicit approval from the environment owner.
<!-- TRI:END -->
