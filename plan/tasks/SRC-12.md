+++
id = "SRC-12"
title = "Scrobbling"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-01", "LIB-06", "ENG-05"]
resources = ["crates/au-scrobble/", "crates/au-engine/src/handlers/scrobble/", "crates/au-engine/tests/scrobble.rs"]
requirements = ["R-SYN-03"]
+++

# SRC-12 · Scrobbling

**Goal:** Every listen is counted once, everywhere the user wants, also after a flight.

**Read:** [02-provider](../contracts/02-provider.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`ScrobbleRule` (when a play counts), `ListenBrainz`, `LastFm`, a listener that turns the events `PlayStarted` and `PlayEnded` into outbox entries, and the handler for `Settings: Login, Logout` with `SettingsSlice.logins`.

## Tests first

- `counts_at_half_or_four_minutes`, of the time really heard (`heard_ms`), not of position.
- `seeking_back_does_not_count_twice`; repeating the song does.
- `offline_plays_are_sent_later` with their original time, in batches of 50 (Last.fm) and 100 (ListenBrainz).
- `server_track_is_not_scrobbled_twice`: when the server forwards to Last.fm itself, the user can switch ours off per service.
- `lastfm_signature`: matches the documented example.
- `lastfm_browser_login`: `Login` opens the browser (`UiRequest::Browse`), shows `Waiting` with the same address, and becomes `On` by itself once the user agreed.
- `invalid_token_pauses_service_and_asks`.

## Build

- Now-playing goes out after 5 s and is never queued.
- Last.fm needs an API key and secret from the owner; read them at build time from the environment. Without them, the service is hidden.

## Verify

```sh
cargo test -p au-scrobble --locked
cargo test -p au-engine --locked --test scrobble
```

## Done when

- Both services confirmed with test accounts, or listed as unconfirmed.
