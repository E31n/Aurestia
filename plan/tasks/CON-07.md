+++
id = "CON-07"
title = "Command line control"
milestone = "M6"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-07", "PLT-02"]
resources = ["apps/ctl/", "crates/au-platform/src/ipc/", "crates/au-platform/tests/ipc.rs"]
requirements = ["R-CLI-01"]
+++

# CON-07 · Command line control

**Goal:** Scripts and status bars can drive Aurestia.

**Read:** [04-engine](../contracts/04-engine.md)

## Interfaces

`aurestia-ctl play|pause|next|prev|seek|volume|like|queue|search|status|watch|preset`, with `--json`. `aurestia-ctl do <action> [--<argument> <value>]` runs any action a tile can ([07-widgets](../contracts/07-widgets.md#actions)).

## Tests first

- `every_command_reaches_the_engine`, and `do` with every action of the catalogue.
- `watch_streams_changes` as one JSON object per line.
- `only_this_user_can_connect`.
- `not_running_is_a_clear_message` and exit code 3.

## Build

- Named pipe on Windows, Unix socket elsewhere, both limited to the current user.

## Verify

```sh
cargo test -p aurestia-ctl --locked
cargo test -p au-platform --locked --test ipc
```

## Done when

- `aurestia-ctl --help` is enough to use it.
