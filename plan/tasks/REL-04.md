+++
id = "REL-04"
title = "Performance harness"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["APP-01"]
resources = ["tools/perf/", "plan/quality.md"]
requirements = ["R-Q-03"]
+++

# REL-04 · Performance harness

**Goal:** Every budget has a number, and a slower build is noticed.

**Read:** [quality](../quality.md)

## Tests first

- `reports_all_budgets`: one command prints a table with target, result and pass or fail for each desktop row.
- `detects_a_planted_regression`: a build with an added 20 ms sleep in search is flagged.

## Build

- Generated 50 000-track library, the same every time. 5 runs, report the median and the spread.
- Compare two builds on the same machine by alternating them (A B B A).
- Machine facts and commit go into the report. It runs on the owner's PC only: numbers from rented machines say nothing.

## Verify

```sh
cargo run --release --manifest-path tools/perf/Cargo.toml -- --quick
```

## Done when

- First real numbers are in `plan/quality.md`, confirmed or changed by the owner.
