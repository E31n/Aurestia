+++
id = "SRC-14"
title = "Music from this computer in the browser"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-03", "PLT-06"]
resources = ["crates/au-provider-local/src/web/", "crates/au-provider-local/tests/web.rs"]
requirements = ["R-LIB-01"]
+++

# SRC-14 · Music from this computer in the browser

**Goal:** The web app plays files from the user's own disk, without uploading them anywhere.

**Read:** [02-provider](../contracts/02-provider.md), [architecture](../architecture.md)

## Interfaces

`WebLocalProvider::new(id, WebFolder)` implementing `MediaProvider`. Streams are `StreamSource::Blob`.

## Tests first

In headless Chrome:
- `pick_scan_play_seek` with a folder of fixtures.
- `folder_returns_after_reload`; when the browser asks again, the source shows `NeedsLogin` with a button, and nothing is lost.
- `picked_files_are_copied` where folders cannot be opened (Firefox, Safari), with the space they need shown first.
- `nothing_leaves_the_browser`: no request is made while scanning.

## Build

- Tags through `au_meta::read`, which needs no file system. Read only the parts of a file that are needed.

## Verify

```sh
wasm-pack test --headless --chrome crates/au-provider-local -- --test web
```

## Done when

- 2 000 files scan in under 60 s in Chrome.
