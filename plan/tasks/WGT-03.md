+++
id = "WGT-03"
title = "What widgets may do"
milestone = "M3"
size = "M"
role = "primary"
review = "deep"
gate = "owner"
depends = ["WGT-01", "WGT-02"]
resources = ["crates/au-widgets/src/host/", "crates/au-widgets/tests/host.rs"]
requirements = ["R-HOM-06"]
+++

# WGT-03 · What widgets may do

**Goal:** Give widgets just enough of the player, and nothing else.

**Read:** [07-widgets](../contracts/07-widgets.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`WidgetHost::new(engine_view, net, storage)`: mounts widgets, builds `ctx` from slices, runs actions, throttles renders, publishes `WidgetsSlice`.

## Tests first

- `missing_permission_is_undefined`, for each permission.
- `actions_need_playback_control` and are limited to 5 per second.
- `net_rules`: only the exact host, only HTTPS, no redirects to other hosts, no private addresses after resolving, size and rate limits, no cookies.
- `storage_is_separate_and_small`.
- `renders_only_on_relevant_change`: a widget without `nowPlaying` does not run when the song changes.
- `three_strikes_suspend` and `restart_works`.
- `no_source_addresses`: no field a widget can read contains a server address, a path or a user name.

## Build

- `ctx.library` answers come from the query API with at most 50 items.
- Cover ids are opaque numbers; a widget can show a cover but not read it.

## Verify

```sh
cargo test -p au-widgets --locked --test host
```

## Done when

- The owner approved the permission list and its wording.
