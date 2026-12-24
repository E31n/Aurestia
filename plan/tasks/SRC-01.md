+++
id = "SRC-01"
title = "HTTP client"
milestone = "M1"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-net/src/http/", "crates/au-net/tests/http.rs"]
requirements = ["R-Q-04"]
+++

# SRC-01 · HTTP client

**Goal:** One polite, private HTTP client for every service, natively and in the browser.

**Read:** [01-core](../contracts/01-core.md), [02-provider](../contracts/02-provider.md), [04-engine](../contracts/04-engine.md)

## Interfaces

```rust
pub struct Net; impl Net { pub fn new(cfg: NetConfig, rt: Arc<dyn Runtime>) -> Arc<Self>; pub async fn send(&self, req: Request) -> Result<Response, CoreError>; pub async fn open(&self, req: Request) -> Result<BodyStream, CoreError>; pub fn set_offline_only(&self, on: bool); }
pub struct Request { pub method: Method, pub url: Url, pub headers: Headers, pub body: Body, pub timeout_ms: u32, pub retry: Retry, pub service: Service /* 01-core */, pub max_bytes: Option<u64>, pub public_only: bool }
```

## Tests first

- `retries_only_when_safe`: GET retries on 502, 503, 504 and timeouts with growing pauses; POST does not unless marked idempotent.
- `honours_retry_after`: 429 with `Retry-After: 7` waits 7 virtual seconds.
- `offline_only_blocks_outside_services`: with the switch on, everything except `Service::Source` fails with `PermissionDenied` before any connection.
- `secrets_never_logged`: a request with a token in the header and in the query produces logs and errors without it.
- `public_only_refuses_the_home_network`: loopback, private, link-local and IPv6-mapped addresses, checked after resolving the name and again at every redirect; the connection goes to the address that was checked. Browsers hide addresses, so there this is skipped with a reason.
- `too_large_body_stops_early`: the connection closes once `max_bytes` is passed.
- `per_host_limit`: at most 6 requests at once per host; `Service::Art` at most 1 per second per host.
- `two_kinds_of_encryption`: with both providers of rustls in the program, as in the full desktop build, a client still starts.

## Build

- `reqwest` with rustls and the system certificate store natively, `fetch` on the web. An untrusted certificate is `ErrorCode::Certificate` with its fingerprint; a source that has this fingerprint in its options is accepted.
- One function installs `ring` as the provider of rustls, once per program, before anything makes a client. With two providers built in, rustls picks none and panics. `Net::new` calls it, and `Net` lends its certificate rules to the web sockets of `au-connect`.
- User agent `Aurestia/<version>`. Browsers do not allow setting it; skip it there.
- Redirects: at most 5, never from `https` to `http`, never forward `Authorization` to another host.
- Status codes map to `ErrorCode` in one place.

## Verify

```sh
cargo test -p au-net --locked --test http
cargo check -p au-net --locked --target wasm32-unknown-unknown
```

## Done when

- No other crate uses `reqwest` directly.
