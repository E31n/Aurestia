+++
id = "SRC-09"
title = "HTTP source plugins"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["SRC-01", "FND-04"]
resources = ["crates/au-provider-http/"]
requirements = ["R-SRC-02", "R-SRC-01"]
+++

# SRC-09 · HTTP source plugins

**Goal:** Anyone can connect a new kind of source without changing Aurestia.

**Read:** [09-source-plugin](../contracts/09-source-plugin.md), [02-provider](../contracts/02-provider.md)

## Interfaces

`HttpPluginProvider::connect(cfg, secret, net, rt) -> Result<Self, CoreError>` implementing `MediaProvider`.

## Tests first

- `manifest_drives_capabilities`; an unknown capability is ignored.
- `not_indexable_is_never_scanned`: `scan` returns at once with nothing.
- `stream_url_rules`: `http` on another host is refused with a clear message; expired URLs are resolved again.
- `hostile_replies`: 50 MB body, 1 million items, HTML instead of JSON, control characters in titles, nested JSON 10 000 deep. All end in an error or trimmed data within the time limit.
- `other_sources_are_never_mentioned`: requests contain nothing about them.
- `newer_protocol_is_explained`: `asp: 2` says the app must be updated.

## Build

- Limits from the contract are enforced by `Net` options, not by trust.
- `playlistsWrite` with `If-Match`; 412 becomes `Conflict`.

## Verify

```sh
cargo test -p au-provider-http --locked
```

## Done when

- Every call in the protocol table is covered.
