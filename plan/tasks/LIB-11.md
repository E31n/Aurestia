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

`LikeSync` implements `LikeHook`, plus `flush()` for its outbox lane. `compose` connects it to `Hooks.likes`.

## Tests first

- `like_goes_to_every_version`: a merged track is liked on both servers, and both items of it on one server.
- `every_case_of_songs_py`: the random test of `plan/tools/songs.py`, here with `FakeProvider`s and the real store.
- `change_over_there_arrives` and goes on to the other servers. `waiting_change_wins`.
- `one_at_a_time`: a second change of the same item and field is sent only after the answer or the timeout of the first; other items do not wait.
- `first_sync_unites`: likes from both sides are kept; nothing is unliked on the first contact.
- `a_song_of_its_own_keeps_its_like`: the file on the server gets new tags before the local one, so the store gives it a new track. After the next scan that is liked too, and the server was never told to unlike, also when our own like was still under way. A scan that looked before the server confirmed an unlike does not bring the like back, also when the file moved to another track in that scan.
- `partial_scans_lose_nothing`: a server that only sends what changed, with a like of ours under way at that moment.
- `half_star_servers`: ratings map 1 to 5 both ways without drifting.
- `source_without_ratings` keeps them local, without errors.

## Build

- `LikeSync` sends its own outbox lane: after a change, when a source comes back, and every 5 minutes while something waits.
- Follow "How likes and ratings travel" in [05-store](../contracts/05-store.md#how-likes-and-ratings-travel) to the letter; `plan/tools/songs.py` is the reference.
- A server that refuses for good (the song is gone there, no permission) drops the entry at once, so nothing waits forever.

## Verify

```sh
cargo test -p au-library --locked --test likes
```

## Done when

- A random test with two devices and one server always ends in the same state on all three.
