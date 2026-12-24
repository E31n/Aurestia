# TRI Project Configuration

This directory contains repository-specific TRI orchestration configuration shared via Git.

## Files

- `config.json` — Project policies, detected build/test/lint commands, state branch, concurrency limits.
- `agents.json` — Maintainer-approved dynamic environment and role-to-model registry (no secrets!).
- `resources.json` — Ownership boundaries, shared contracts, and protected paths.
- `protocol.md` — Distributed development lifecycle protocol.
- `workflow.ts` — Generated durable native T3 workflow template.
- `.local/` — Git-ignored local session state and template manifest (never commit).

## Quick commands

```bash
tri doctor
tri configure
tri agents list
tri session start
tri status
tri register
```

## Onboarding a teammate

After pulling this repository:

```bash
tri doctor
tri register
```

Each environment owner must separately approve their own environment's participation and remote execution policy.

## Upgrading TRI templates

```bash
tri update --dry-run
tri update
```

## Removing TRI

```bash
tri uninstall --dry-run
tri uninstall
```
