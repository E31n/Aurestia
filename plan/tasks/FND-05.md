+++
id = "FND-05"
title = "Checks on this PC, workflows by hand"
milestone = "M0"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["FND-02"]
resources = [".github/workflows/ci.yml", "tools/ci/", "tools/check.py"]
requirements = ["R-Q-01"]
+++

# FND-05 · Checks on this PC, workflows by hand

**Goal:** One command proves a change is healthy before it is merged, without spending a GitHub minute.

**Read:** [quality](../quality.md), [architecture](../architecture.md)

## Interfaces

- `python tools/check.py [--base critical] [--all] [--fast]`: runs the list in `quality.md` for what changed since the base, prints one line per check and a summary, exit code 1 on failure.
- `tools/ci/check_layers.py`: compares `cargo metadata` with the table in `plan/architecture.md`.
- `tools/ci/changed_crates.py BASE`: the crates a diff touches plus everything that depends on them.
- `.github/workflows/ci.yml`: only `workflow_dispatch`, with a choice `job` (`linux`, `macos`, `windows`). Each job runs `tools/check.py --all`.

## Tests first

`python -m unittest discover -s tools/ci`:
- `layer_violation_fails`: a fixture where `au-ui-home` depends on `au-engine` is reported with both names.
- `changed_dependents`: touching `au-dsp` selects `au-dsp`, `au-audio`, `au-analysis`, `au-engine`, and not `au-lyrics`.
- `docs_only_is_quick`: a change in `plan/` runs just `plan.py check` and `lobby.py check`.
- `no_automatic_triggers`: every file in `.github/workflows/` has `workflow_dispatch` and none of `push`, `pull_request`, `schedule`. `check.py` runs this test too.

## Build

- On Windows `check.py` loads `tools/enter.ps1` by itself. Cargo steps run one after the other, because they share a target directory; everything else runs beside them.
- Later tasks add workflows of their own, also started by hand only.
- `actions/checkout` from v6.0.3 on; this repository uses SHA-256, and v4 fails with "mismatched algorithms" (seen on 2026-12-24). `tri-validate.yml` shows the pinned commit. Pin every action by commit. `permissions: contents: read`.

## Verify

```sh
python -m unittest discover -s tools/ci
python tools/check.py --all
```

## Done when

- `check.py` for a change in one leaf crate takes under 3 minutes with a warm cache.
- One hand-started `linux` run is green. Ask the owner before starting `macos` or `windows`.
