+++
id = "FND-05"
title = "Continuous integration"
milestone = "M0"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["FND-02"]
resources = [".github/workflows/ci.yml", ".github/workflows/nightly.yml", "tools/ci/"]
requirements = ["R-Q-01"]
+++

# FND-05 · Continuous integration

**Goal:** Every push proves the workspace is healthy; heavy platforms are checked every night.

**Read:** [quality](../quality.md), [architecture](../architecture.md)

## Interfaces

- `tools/ci/check_layers.py`: compares `cargo metadata` with the table in `plan/architecture.md`.
- `tools/ci/changed_crates.py BASE`: prints the crates a diff touches plus everything that depends on them.

## Tests first

`python -m unittest discover -s tools/ci`:
- `layer_violation_fails`: a fixture where `au-ui-home` depends on `au-engine` is reported with both names.
- `changed_dependents`: touching `au-dsp` selects `au-dsp`, `au-audio`, `au-analysis`, `au-engine`, and not `au-lyrics`.

## Build

- `ci.yml` on pull requests and pushes to `critical`, Linux only: fmt, clippy `-D warnings`, tests of changed crates, layer check, WASM check, `cargo deny`, `python plan/tools/plan.py check`, `python plan/tools/lobby.py check`. Documentation-only changes run just the two Python checks.
- `nightly.yml`: Windows and macOS `cargo check`, full Linux tests, Android build. Later tasks add jobs in their own workflow files.
- Cache cargo by lock file. Cancel older runs of the same branch.
- Pin actions by commit SHA. `permissions: contents: read`.
- `actions/checkout` from v6.0.3 on; this repository uses SHA-256, and v4 fails with "mismatched algorithms" (seen on 2026-12-24). `tri-validate.yml` shows the pinned commit.

## Verify

```sh
python -m unittest discover -s tools/ci
```

## Done when

- A pushed branch shows a green run in under 15 minutes with a warm cache.
