+++
id = "LIB-09"
title = "Ingest pipeline"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["LIB-02", "LIB-03", "LIB-08"]
resources = ["crates/au-library/src/ingest/", "crates/au-library/tests/ingest.rs"]
requirements = ["R-LIB-01", "R-LIB-05"]
+++

# LIB-09 · Ingest pipeline

**Goal:** Turn whatever a provider scans into library rows, safely and with progress.

**Read:** [02-provider](../contracts/02-provider.md), [05-store](../contracts/05-store.md)

## Interfaces

```rust
pub struct Ingest; impl Ingest { pub fn new(db: Db, rt: Arc<dyn Runtime>, readings: Option<Arc<dyn Readings>>, likes: Option<Arc<dyn LikeHook>>) -> Self;
    pub async fn run(&self, provider: &dyn MediaProvider, full: bool, progress: watch::Sender<ScanProgress>, cancel: CancelToken) -> Result<ScanOutcome, CoreError>; }
pub struct ScanProgress { pub done: u32, pub total: Option<u32> }          // as `SourceState::Syncing` shows it
pub struct ScanOutcome { pub stats: UpsertStats, pub missing: u32, pub cursor_saved: bool }
```

## Tests first

- `second_scan_changes_nothing`: rescanning an unchanged library reports 0 new and writes no rows.
- `failed_scan_removes_nothing`: a provider that dies half way leaves all earlier tracks, and the old cursor.
- `renamed_file_keeps_likes`: the same recording under a new path keeps its state and playlists, with and without a track number, when the new name comes long before the old one is known to be missing, and when the user liked the new one in between.
- `manual_split_survives_rescan` and `manual_merge_survives_rescan`.
- `cancel_stops_within_one_batch` with `Cancelled`: what is stored stays, the cursor is the old one, nothing counts as removed.
- `back_again_is_not_missing`: a drive was unplugged and comes back; `unchanged` items lose their `missing_since` and are not deleted 30 days later. When the track of such an item has become another song meanwhile, it gets one of its own, as in rule 2 of [05-store](../contracts/05-store.md#which-song-an-item-belongs-to).
- `cursor_waits_for_likes`: when `LikeHook::scanned` says false, the old cursor stays.
- `a_fast_source_waits`: with a slow database, at most two batches are in memory, and the new cursor is saved only after the last row.
- `one_bad_item_is_skipped`: an item with an empty title is stored under its file name; one with zero duration is kept.

## Build

- `ScanSink` implementation keys items (`matching::key_track`), writes batches of 500 with `LibraryRepo` and updates the progress. After the last row it asks `LikeHook::scanned`, then it saves the cursor with `SourceRepo::scanned`.
- The store writes the rows of the search with the songs, so they are found at once. The search list in memory belongs to the engine, which warms it after the scan (ENG-07). Nothing to do here.
- Removals are applied only after a complete scan. Missing items get `missing_since`; they are deleted after 30 days.
- Which song an item belongs to is decided in the store ([05-store](../contracts/05-store.md#which-song-an-item-belongs-to)), not here.

## Verify

```sh
cargo test -p au-library --locked --test ingest
```

## Done when

- 50 000 fake tracks ingest in under 30 s in release, with progress at least every 250 ms.
