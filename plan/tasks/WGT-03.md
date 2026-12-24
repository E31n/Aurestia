+++
id = "WGT-03"
title = "Widget host: permissions, refresh, network"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "owner"
depends = ["WGT-01", "WGT-02", "WGT-05", "WGT-06", "SRC-01"]
resources = ["crates/au-widgets/src/host/", "crates/au-widgets/tests/host.rs"]
requirements = ["R-HOM-06", "R-HOM-08"]
+++

# WGT-03 · Widget host: permissions, refresh, network

**Goal:** Every widget gets what it was allowed, exactly when it needs it, and nothing else.

**Read:** [07-widgets](../contracts/07-widgets.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`WidgetHost::new(source: Arc<dyn AppData>, net, storage)`: mounts widgets, runs them when something they use changes, throttles, keeps the last good frame, publishes one frame stream per mounted widget and `WidgetsSlice` for the rest.

## Tests first

- `missing_permission_is_empty` in blocks and `undefined` in scripts, for each topic.
- `actions_need_their_permission`, and a script may run them only while it answers a press, at most 4. `app.command` hands on the grants of the widget, so the shell can check the command itself.
- `runs_only_on_relevant_change`: a widget that does not use `playing` does not run when the song changes. Four topics changing within 16 ms are one run.
- `mount_again_is_a_new_size`: the script keeps its state, frames stay in order, the last one fits the new size. `last_frame_stays` after `Unmount` until the tile is gone.
- `built_in_and_own_need_no_dialog`; `installed_shows_a_review`.
- `net_rules`: only scripts, only the exact host, only HTTPS, no redirects to other hosts (in the browser none at all: `redirect: "error"`, because the answer comes too late to stop one), `public_only`, size and rate limits, no cookies. Every request is `Service::Widget`, so "offline only" stops it.
- `storage_is_separate_and_small`.
- `three_strikes_suspend` and `restart_works`.
- `no_source_addresses`: no value a widget can read contains a server address, a path or a user name.
- `preview_never_acts`: a widget in the builder shows data, but its actions run only through "Try it".

## Build

- 60 mounted widgets with a song change every second cost under 2 % of one core.
- Cover ids are opaque numbers; a widget can show a cover but not read it.
- Folders and pictures of widgets through `Files`.

## Verify

```sh
cargo test -p au-widgets --locked --test host
```

## Done when

- The owner approved the permission list and its wording.
