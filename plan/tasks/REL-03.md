+++
id = "REL-03"
title = "Tests against real servers"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-06", "SRC-08"]
resources = ["tests/servers/", ".github/workflows/servers.yml"]
requirements = ["R-LIB-01", "R-SYN-02"]
+++

# REL-03 · Tests against real servers

**Goal:** A new Navidrome or Jellyfin release cannot break us unnoticed.

**Read:** [02-provider](../contracts/02-provider.md), [quality](../quality.md)

## Tests first

For the newest and the previous release of each server:
- connect, scan, stream original and transcoded, seek, like, playlist round trip, report a play, read lyrics.

## Build

- `docker compose` with a small generated library (from `au-testkit`), created on start.
- Runs on any machine with Docker. The workflow does the same, started by hand: before a milestone, and when a server has a new release. Results as a table in the run summary.

## Verify

```sh
docker compose -f tests/servers/compose.yml run --rm tests
```

## Done when

- Green for both servers, both versions.
