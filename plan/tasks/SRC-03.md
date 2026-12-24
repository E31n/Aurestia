+++
id = "SRC-03"
title = "Local folder source"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-02"]
resources = ["crates/au-provider-local/"]
requirements = ["R-LIB-01", "R-LIB-04"]
+++

# SRC-03 · Local folder source

**Goal:** Folders on this computer become a source that notices changes by itself.

**Read:** [02-provider](../contracts/02-provider.md)

## Interfaces

`LocalProvider::new(id: SourceId, roots: Vec<Root>, rt: Arc<dyn Runtime>)` with `Root { id: String, path: PathBuf }`, implementing `MediaProvider`, plus `watch(&self) -> mpsc::Receiver<Vec<PathBuf>>` with changes collected for 2 s.

## Tests first

- `long_and_unicode_paths`: a 300-character Windows path, emoji, trailing dots, and a name in NFD form all scan and play.
- `unchanged_folders_are_not_reread`: a second scan opens no file in a folder where names, sizes and times are the same as in `ScanSink::known`, and reports its items with `unchanged`.
- `third_artist_makes_a_compilation`: a new file in a folder of two makes all three one compilation; removing it again undoes that.
- `same_name_in_two_folders`: two roots that both hold `Album/01.flac` give two songs. Pointing a root to a new place keeps every item.
- `change_feed`: add, edit, rename and delete are reported once each.
- `unplugged_drive_is_offline_not_empty`: a missing root returns `Offline` and removes nothing.
- `links_do_not_loop`: a folder link pointing to its parent ends.
- `skips_junk`: hidden folders, `.nomedia` folders, files under 10 KB.

## Build

- Items are `<root id>/<path below the root>` with `/`. On Windows open through the `\\?\` form.
- Go folder by folder. When anything in a folder changed, read all of it again and run `mark_compilations` before sending it.
- Read files with 4 worker threads; keep order out of it.
- `notify` for watching; fall back to a rescan every 30 minutes on network drives.
- `resolve` returns `StreamSource::File`.

## Verify

```sh
cargo test -p au-provider-local --locked
```

## Done when

- 10 000 files scan in under 60 s from an SSD, and an unchanged rescan in under 3 s.
