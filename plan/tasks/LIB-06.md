+++
id = "LIB-06"
title = "Outbox and media repositories"
milestone = "M2"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-01", "LIB-02", "LIB-03", "LIB-04"]
resources = [
  "crates/au-store/src/outbox/",
  "crates/au-store/src/media/",
  "crates/au-store/tests/outbox.rs",
  "crates/au-store/tests/media.rs",
  "crates/au-store/migrations/0004_lyric_lines.sql",
  "crates/au-store/src/library/unite.rs",
  "crates/au-store/src/search/",
  "crates/au-store/src/state/",
  "crates/au-store/tests/library/",
  "crates/au-store/tests/search.rs",
  "crates/au-store/tests/state.rs",
]
requirements = ["R-SYN-03", "R-OFF-02"]
+++

# LIB-06 · Outbox and media repositories

**Goal:** Nothing the user does offline is lost, and every cached file is accounted for.

**Read:** [05-store](../contracts/05-store.md), [01-core](../contracts/01-core.md)

## Interfaces

`OutboxRepo` and `MediaRepo` from the contract.

## Tests first

- `newer_change_replaces_older`: like, unlike, like with one `dedupe_key` leaves one entry with the last state.
- `late_answer_hurts_nobody`: a like is on its way, the user unlikes, then the server confirms the like. The unlike still waits. The same with `fail`.
- `change_and_entry_belong_together`: when either cannot be written, neither is.
- `lanes_are_independent` and each lane is delivered in order.
- `backoff_schedule`: retries after 5 s, 30 s, 5 min, 1 h, then every 6 h; dropped after 30 days with a notice record.
- `survives_restart_between_send_and_ack`: an entry is never lost; it may be sent twice.
- `lru_eviction`: evicts the least recently used unpinned entries until under the limit, never pinned ones.
- `not_found_lyrics_expire` after 14 days.
- `chosen_lyrics_are_searchable`: choosing, replacing and removing lyrics changes `lyrics_fts` in the same transaction.
- `own_lyrics_follow_a_joined_song`: they stay chosen and are found under the song that stays.

## Build

- Payloads are typed and serialised to JSON with a version number, those of likes (LIB-04) too.
- The lines for the search come with the lyrics; the store reads no lyrics format.

## Verify

```sh
cargo test -p au-store --locked --test outbox --test media --test search --test state --test library
```

## Done when

- Both test files pass.
