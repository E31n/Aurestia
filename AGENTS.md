# Aurestia

A music player with a home screen people can rebuild completely. Rust core, GPUI on desktop and web, Jetpack Compose on Android. Status: M0 has started.

- **The plan is in [plan/](plan/README.md).** That page says what to read next for your role.
- **Windows builds** Run `& ./tools/enter.ps1` in the PowerShell process that runs Cargo, including in worktrees. LLVM is installed on this PC with the Android NDK. Before reporting a missing compiler or `bindgen` library, check `llvmBin` and `libclangPath` in `& ./tools/enter.ps1 -Json`. See [the build instructions](plan/COMMON.md#commands).
- Got a brief or a card? Do only that card, by the rules in [plan/COMMON.md](plan/COMMON.md). Do not claim, merge or push.
- Reviewing? Follow [plan/REVIEW.md](plan/REVIEW.md). Running agents? Follow [plan/orchestration.md](plan/orchestration.md). `python plan/tools/plan.py` does ready, claim, brief, verify and done. It calls `tri` and also checks the task order, which `tri` does not.
- After editing the plan: `python plan/tools/plan.py index`, then `check`.

Where this section and the TRI block below differ, this section wins:

- **Tests** Ask the owner once per task before running tests, including commands that run tests indirectly. Briefly say which tests you plan to run and why, then wait for approval. An explicit request to run those tests counts as approval. Group related changes and run the smallest relevant set once when the work is ready. Skip routine test runs for documentation-only edits. Reuse passing results and rerun only for relevant changes, failures or required merge checks. One approval covers the agreed scope and necessary retries. If approval is missing, report any outstanding merge checks.
- **Merging:** a card goes into `develop` when its tests and every check pass, run by the coordinator on exactly that commit. The reviewer looks at everything before it goes into `critical`, and `critical` changes only with the owner's yes to a batch. Cards with `gate = "owner"` need that yes before `develop` as well (ADR-64).
- **Pushing:** only the coordinator pushes: `develop` after a merge, `critical` after an approved batch. Never force.
- **CI:** Start build, test and site workflows by hand (ADR-24). The owner approved one exception for package distribution. AUR and WinGet each support manual dispatch and publication of a stable GitHub release. Keep preview runs free of registry credentials.
- Every commit must update [CHANGELOG.md](CHANGELOG.md), including changes to code, tests, docs, tooling and repository policy. Add or refine a meaningful entry under `## [Unreleased]` describing the effect for users or contributors. Consolidate related changes and avoid duplicate or filler entries. In the release commit, move the accumulated entries into the dated version section and leave Unreleased ready for the next commit.
- **Commits:** small and conventional, by the owner's account. No `Co-Authored-By`, no "Generated with" lines and no names of AI tools, models or agents, whatever your tool adds.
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
