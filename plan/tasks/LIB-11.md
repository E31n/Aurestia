+++
id = "LIB-11"
title = "Likes and ratings that sync both ways"
milestone = "M2"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["LIB-04", "LIB-06", "LIB-08"]
resources = ["crates/au-library/src/likes/", "crates/au-library/tests/likes.rs"]
requirements = ["R-SYN-01"]
+++

# LIB-11 · Likes and ratings that sync both ways

**Goal:** A like made anywhere shows up everywhere, and offline changes are not lost.

**Read:** [02-provider](../contracts/02-provider.md), [05-store](../contracts/05-store.md)

## Interfaces

`LikeSync::{local_change(track, state), pull(source, remote), flush()}`. `compose` connects it to `Hooks.likes`.

## Tests first

- `like_goes_to_every_version`: a merged track is liked on both servers.
- `remote_change_wins_if_newer`, and a local change still waiting in the outbox wins over an older remote state.
- `first_sync_unites`: likes from both sides are kept; nothing is unliked on the first contact.
- `half_star_servers`: ratings map 1 to 5 both ways without drifting.
- `source_without_ratings` keeps them local, without errors.

## Build

- `LikeSync` sends its own outbox lane: after a change, when a source comes back, and every 5 minutes while something waits.
- Servers rarely send change times. Compare with the last state both sides agreed on (`state_base`), and renew it only when the server has confirmed.
- A change and its outbox entry are one transaction (`StateRepo::set_liked(track, on, push)`).

## Verify

```sh
cargo test -p au-library --locked --test likes
```

## Done when

- A random test with two devices and one server always ends in the same state on all three.
