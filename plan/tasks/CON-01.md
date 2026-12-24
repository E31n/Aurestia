+++
id = "CON-01"
title = "Relay: web host and safe proxy"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "owner"
depends = ["FND-04"]
resources = ["apps/relay/src/main.rs", "apps/relay/src/host/", "apps/relay/src/proxy/", "apps/relay/tests/", "apps/relay/README.md"]
requirements = ["R-Q-05", "R-HOM-03"]
+++

# CON-01 · Relay: web host and safe proxy

**Goal:** One small program that serves the web app correctly and fetches what browsers may not.

**Read:** [decisions](../decisions.md), [06-home](../contracts/06-home.md), [02-provider](../contracts/02-provider.md)

## Interfaces

`aurestia-relay --listen 0.0.0.0:7700 --web-dir <dir> [--art-host <host>]… [--server <name>=<url>]…`
- `/`: the web app with `COOP`, `COEP`, caching and compression.
- `/proxy/art?url=`: only allowed art hosts.
- `/proxy/server/<name>/…`: passes requests to a server from the command line, for servers that block browsers.

## Tests first

- `isolation_headers_on_every_page`.
- `art_only_from_allowed_hosts`: default `arknights.wiki.gg`, `www.zerochan.net`, `static.zerochan.net`, `s1.zerochan.net`, `s3.zerochan.net`. A redirect to another host is refused.
- `no_way_into_the_home_network`: loopback, private, link-local and IPv6-mapped addresses are refused after resolving the name, and the connection goes to the address that was checked.
- `limits`: 32 MB, 15 s, images only, 60 requests per minute and client.
- `server_proxy_adds_nothing`: no stored passwords; request headers other than an allow list are dropped.
- `is_not_an_open_proxy`: an unknown server name is 404; other methods than the listed ones are 405.

## Build

- `axum`. No state on disk. Logs contain host and status, never the full URL.
- Art requests use the honest user agent described in `06-home.md`.

## Verify

```sh
cargo test -p aurestia-relay --locked
```

## Done when

- The owner approved the security notes in `apps/relay/README.md`.
