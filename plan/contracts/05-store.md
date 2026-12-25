# 05 · Store

One SQLite database for every platform: `rusqlite` bundled on native, `sqlite-wasm-rs` with the OPFS `sahpool` VFS in a worker on the web. FTS5 is compiled in on both (verified in both build scripts). The schema needs SQLite 3.43 or later; `Db::open` checks it.

## Access

```rust
pub struct Db;                                        // cheap clone
impl Db {
    pub fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> BoxFut<'static, Result<Db, CoreError>>;   // runs migrations. A damaged file is moved aside and replaced by the newest good backup
    pub fn recovered(&self) -> Option<Recovered>;                                                // told once, by the `Db` that was opened then. The engine makes a lasting warning of it
    pub fn read<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static) -> BoxFut<'static, Result<T, CoreError>>;
    pub fn write<T: Send + 'static>(&self, label: &'static str, f: impl FnOnce(&Transaction) -> rusqlite::Result<T> + Send + 'static) -> BoxFut<'static, Result<T, CoreError>>;
}
pub struct DbConfig { pub location: DbLocation, pub readers: u8 }
pub enum DbLocation { File(PathBuf), Opfs(String), Memory }
pub enum Recovered { Backup { from: UnixMs }, Empty }
```

- One writer thread, 4 readers on native. In the browser one connection, in the same worker as the engine, so a closure simply runs there.
- `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5000`, `temp_store=MEMORY`. `journal_mode=WAL` on native, `TRUNCATE` in the browser, because `sahpool` has no WAL. `Db::open` reads the mode back.
- Closing a `Db` waits for what was asked, then leaves exactly one file. A closure that panics is the trouble of whoever sent it: they get `Internal`, a transaction rolls back, and the rest goes on.
- Only `au-store` contains SQL. Every other crate goes through a repository.

## Migrations

- `crates/au-store/migrations/NNNN_name.sql`, embedded at build time and applied in order inside one transaction each. The build script finds them, so a new file is all a card adds. Applied files never change.
- `0001_core.sql` is the schema below. Numbers 0002 to 0999 are handed out by the coordinator when a task needs one, so two tasks never pick the same number.

## Schema

```sql
CREATE TABLE sources (id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, name TEXT NOT NULL, base_url TEXT, username TEXT, enabled INTEGER NOT NULL DEFAULT 1,
  priority INTEGER NOT NULL DEFAULT 0, options_json TEXT NOT NULL DEFAULT '{}', sync_cursor TEXT, last_sync_at INTEGER, created_at INTEGER NOT NULL) STRICT;
CREATE TABLE covers (id INTEGER PRIMARY KEY AUTOINCREMENT, source_id INTEGER REFERENCES sources(id) ON DELETE CASCADE, cover_key TEXT NOT NULL, content_hash TEXT, palette_json TEXT,
  UNIQUE (source_id, cover_key)) STRICT;
CREATE TABLE artists (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, sort_name TEXT NOT NULL, mbid TEXT, match_key TEXT NOT NULL UNIQUE, cover_id INTEGER REFERENCES covers(id) ON DELETE SET NULL) STRICT;
CREATE TABLE albums (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, sort_title TEXT NOT NULL, artist_id INTEGER REFERENCES artists(id), year INTEGER, mbid TEXT, match_key TEXT NOT NULL UNIQUE,
  cover_id INTEGER REFERENCES covers(id) ON DELETE SET NULL, compilation INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL) STRICT;
CREATE TABLE tracks (id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, sort_title TEXT NOT NULL, reading TEXT NOT NULL DEFAULT '', album_id INTEGER REFERENCES albums(id) ON DELETE SET NULL, duration_ms INTEGER NOT NULL, year INTEGER,
  mbid TEXT, match_key TEXT NOT NULL, cover_id INTEGER REFERENCES covers(id) ON DELETE SET NULL,
  trim_start_ms INTEGER NOT NULL DEFAULT 0, trim_end_ms INTEGER, added_at INTEGER NOT NULL, hidden INTEGER NOT NULL DEFAULT 0, pin TEXT UNIQUE) STRICT;
CREATE INDEX tracks_match ON tracks(match_key);
CREATE INDEX tracks_mbid ON tracks(mbid) WHERE mbid IS NOT NULL;
CREATE INDEX tracks_sort ON tracks(hidden, sort_title, id);
CREATE TABLE track_artists (track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, position INTEGER NOT NULL, artist_id INTEGER NOT NULL REFERENCES artists(id), PRIMARY KEY (track_id, position)) STRICT, WITHOUT ROWID;
CREATE INDEX track_artists_artist ON track_artists(artist_id);
CREATE TABLE track_versions (id INTEGER PRIMARY KEY AUTOINCREMENT, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE, item TEXT NOT NULL,
  title TEXT NOT NULL, album_id INTEGER REFERENCES albums(id) ON DELETE SET NULL, disc_no INTEGER, track_no INTEGER, year INTEGER, duration_ms INTEGER NOT NULL, cover_id INTEGER REFERENCES covers(id) ON DELETE SET NULL,
  rg_track_db REAL, rg_track_peak REAL, rg_album_db REAL, rg_album_peak REAL, meta_json TEXT NOT NULL,
  path TEXT, codec TEXT NOT NULL, sample_rate_hz INTEGER, bit_depth INTEGER, channels INTEGER, bitrate_kbps INTEGER, size_bytes INTEGER, modified_at INTEGER, missing_since INTEGER, joined INTEGER NOT NULL, pinned INTEGER NOT NULL DEFAULT 0,
  UNIQUE (source_id, item)) STRICT;
CREATE INDEX track_versions_track ON track_versions(track_id);
CREATE INDEX track_versions_path ON track_versions(source_id, path);
CREATE INDEX track_versions_album ON track_versions(album_id, disc_no, track_no);
CREATE TABLE genres (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE) STRICT;
CREATE TABLE track_genres (track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, genre_id INTEGER NOT NULL REFERENCES genres(id), PRIMARY KEY (track_id, genre_id)) STRICT, WITHOUT ROWID;
CREATE TABLE track_pins (source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE, item TEXT NOT NULL, pin TEXT NOT NULL, PRIMARY KEY (source_id, item)) STRICT, WITHOUT ROWID;
CREATE TABLE track_state (track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE, liked INTEGER NOT NULL DEFAULT 0, liked_at INTEGER, rating INTEGER CHECK (rating BETWEEN 1 AND 5), play_count INTEGER NOT NULL DEFAULT 0,
  skip_count INTEGER NOT NULL DEFAULT 0, last_played_at INTEGER) STRICT;
CREATE TABLE version_state (version_id INTEGER NOT NULL REFERENCES track_versions(id) ON DELETE CASCADE, field TEXT NOT NULL CHECK (field IN ('liked','rating')), seen INTEGER, base INTEGER, base_at INTEGER, PRIMARY KEY (version_id, field)) STRICT, WITHOUT ROWID;
CREATE TABLE plays (id INTEGER PRIMARY KEY, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, source_id INTEGER, started_at INTEGER NOT NULL, played_ms INTEGER NOT NULL, completed INTEGER NOT NULL, device TEXT NOT NULL) STRICT;
CREATE INDEX plays_time ON plays(started_at);
CREATE TABLE bookmarks (id INTEGER PRIMARY KEY AUTOINCREMENT, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, start_ms INTEGER NOT NULL, end_ms INTEGER, label TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL) STRICT;
CREATE TABLE playlists (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, kind TEXT NOT NULL, source_id INTEGER REFERENCES sources(id) ON DELETE SET NULL, remote_key TEXT, remote_rev TEXT, base_json TEXT, rules_json TEXT, cover_id INTEGER REFERENCES covers(id) ON DELETE SET NULL,
  sync TEXT NOT NULL DEFAULT 'localOnly', updated_at INTEGER NOT NULL, UNIQUE (source_id, remote_key)) STRICT;
CREATE TABLE playlist_items (playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE, rank TEXT NOT NULL, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, added_at INTEGER NOT NULL, PRIMARY KEY (playlist_id, rank)) STRICT, WITHOUT ROWID;
CREATE TABLE queues (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, icon TEXT NOT NULL, sort INTEGER NOT NULL, active INTEGER NOT NULL DEFAULT 0, current_ordinal INTEGER, position_ms INTEGER NOT NULL DEFAULT 0, shuffle TEXT NOT NULL DEFAULT 'off',
  shuffle_seed INTEGER NOT NULL DEFAULT 0, repeat_mode TEXT NOT NULL DEFAULT 'off', speed REAL NOT NULL DEFAULT 1.0, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE queue_items (queue_id INTEGER NOT NULL REFERENCES queues(id) ON DELETE CASCADE, ordinal INTEGER NOT NULL, base_order INTEGER NOT NULL, play_order INTEGER NOT NULL, track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, origin TEXT NOT NULL, PRIMARY KEY (queue_id, ordinal)) STRICT, WITHOUT ROWID;
CREATE TABLE outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, lane TEXT NOT NULL, source_id INTEGER REFERENCES sources(id) ON DELETE CASCADE, dedupe_key TEXT, payload_json TEXT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, next_attempt_at INTEGER NOT NULL, created_at INTEGER NOT NULL, UNIQUE (lane, dedupe_key)) STRICT;
CREATE TABLE downloads (version_id INTEGER PRIMARY KEY REFERENCES track_versions(id) ON DELETE CASCADE, state TEXT NOT NULL, quality TEXT NOT NULL, path TEXT, bytes_done INTEGER NOT NULL DEFAULT 0, bytes_total INTEGER, error TEXT, created_at INTEGER NOT NULL) STRICT;
CREATE TABLE cache_entries (key TEXT PRIMARY KEY, kind TEXT NOT NULL, path TEXT NOT NULL, bytes INTEGER NOT NULL, last_used_at INTEGER NOT NULL) STRICT, WITHOUT ROWID;
CREATE INDEX cache_lru ON cache_entries(kind, last_used_at);
CREATE TABLE lyrics (track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE, origin TEXT NOT NULL, lang TEXT NOT NULL DEFAULT '', format TEXT NOT NULL, body TEXT NOT NULL, chosen INTEGER NOT NULL DEFAULT 0, offset_ms INTEGER NOT NULL DEFAULT 0, fetched_at INTEGER NOT NULL, PRIMARY KEY (track_id, origin, lang)) STRICT, WITHOUT ROWID;
CREATE TABLE analysis (track_id INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE, algo_version INTEGER NOT NULL, features BLOB, bpm REAL, beat_grid BLOB, key_pitch INTEGER, key_minor INTEGER, loudness_lufs REAL, silence_head_ms INTEGER, silence_tail_ms INTEGER, analysed_at INTEGER NOT NULL) STRICT;
CREATE TABLE art_cache (url TEXT PRIMARY KEY, image_url TEXT, page_url TEXT, path TEXT NOT NULL, etag TEXT, width INTEGER NOT NULL, height INTEGER NOT NULL, bytes INTEGER NOT NULL, fetched_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE home_presets (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, doc_json TEXT NOT NULL, builtin TEXT UNIQUE, active INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL) STRICT;
CREATE TABLE widgets (id TEXT PRIMARY KEY, version TEXT NOT NULL, manifest_json TEXT NOT NULL, path TEXT NOT NULL, grants_json TEXT NOT NULL, installed_at INTEGER NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE widget_kv (widget_id TEXT NOT NULL REFERENCES widgets(id) ON DELETE CASCADE, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (widget_id, key)) STRICT, WITHOUT ROWID;
CREATE TABLE eq_profiles (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, origin TEXT NOT NULL, curve_json TEXT NOT NULL) STRICT;
CREATE TABLE device_profiles (device_key TEXT PRIMARY KEY, name TEXT NOT NULL, eq_profile_id INTEGER REFERENCES eq_profiles(id) ON DELETE SET NULL, gain_mode TEXT, quality TEXT, volume REAL, updated_at INTEGER NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE settings (key TEXT PRIMARY KEY, value_json TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE VIRTUAL TABLE tracks_fts USING fts5(title, artists, album, genres, reading, content='', contentless_delete=1, tokenize="unicode61 remove_diacritics 2", prefix='2 3');
CREATE VIRTUAL TABLE lyrics_fts USING fts5(body, content='', contentless_delete=1, tokenize="unicode61 remove_diacritics 2");
CREATE TRIGGER tracks_gone AFTER DELETE ON tracks BEGIN DELETE FROM tracks_fts WHERE rowid = old.id; DELETE FROM lyrics_fts WHERE rowid = old.id; END;
```

- `tracks` is one **recording**, `track_versions` is one file or server item. The same recording on an album and its deluxe edition is one track with two versions, each on its own album, so both album pages stay complete.
- **An id is never used twice** (`AUTOINCREMENT`), because ids live on in queues, screens and late events. Whoever comes with the id of something that is gone gets `NotFound`, never another song.
- `track_versions.joined` counts the items of a track in the order they came to it: 1 for the one that was there first.
- `reading` holds the romanised title and artist, so typing `yoru` finds 夜.
- Both search tables only hold the index, not the text. `tracks_fts.rowid` and `lyrics_fts.rowid` are the track id; `lyrics_fts` has the plain text of the chosen lyrics, and the line and its time are then looked up in `lyrics.lines`. That column (`0004_lyric_lines.sql`) has the lines as `au-lyrics` read them, one `ms<TAB>text` each. Whoever saves lyrics hands them over (`StoredLyrics.lines`), so nothing but `au-lyrics` ever reads a lyrics format. Rows with the format `notFound` remember for 14 days that a place had none.
- `playlist_items.rank` is a fractional index string: moving one item rewrites one row.
- Removing a source deletes its versions. A track without versions stays when the user has touched it: liked, rated, bookmarked, trimmed, pinned, given own lyrics, played, or put in a playlist or queue. Otherwise it goes, and the trigger takes its search rows along. Its album stays with it.
- `queue_items`: `base_order` is the order without shuffle, `play_order` the one that is played. When the song that `current_ordinal` names is removed, a trigger moves it on to the next entry in play order, at its beginning.
- Migration 0008 adds `peaks BLOB` to `analysis`. When present it holds 400 bytes, one level from 0 to 255 per equal part of the song.
- `Track.bpm` and `Track.key` come from `analysis`. A version without a gain tag gets `track_db = -18 - loudness_lufs` from there when it is read, so untagged files are levelled too.
- Outbox: `push` with a key that is already waiting puts a **new row with a new id** in its place. So a late answer to the old one (`succeed`, `fail`) touches nothing, and an unlike is never lost behind a like. The change itself and its outbox entries are one transaction.
- `Playlist.rules` is `rules_json`.
- Passwords and tokens are never in this database.

## Which song an item belongs to

The first rule that fits decides. A wrong split is a small annoyance, a wrong join loses a song. [`plan/tools/songs.py`](../tools/songs.py) is the reference for this section and the next two: it runs the schema above and plays the difficult cases.

1. **Pinned by the user.** An item in `track_pins` belongs to the track with that `pin`, which is made when it is missing. Joining two tracks pins every item of both to the one that stays. Splitting pins the item to a new track, and `#<pin>` is added to that track's `match_key`; a `key` itself never contains a `#`. Such a track is closed: nothing joins it by itself, not through the MusicBrainz id either.
2. **Known, and nothing changed** that these rules look at (key, MusicBrainz id, album, disc, number): it stays where it is. An item that was missing is known only when its old key or MusicBrainz id is still that of its track or of another item there, and rule 6 allows it. Otherwise it is new, because its track has become another song meanwhile. This holds as well when its scan calls it `unchanged`.
3. **Known, but its tags changed:** files get new tags one after the other, a server's copy often in a later scan.
   - It is the only item there: its track goes along, with likes and playlists. When another track fits by rule 4, both are joined.
   - Others share its track: it goes where rule 4 says. Its own track fits when the key or MusicBrainz id is the same as before, or when one of the others has the new one. What the track shows proves nothing: that can be the old tags of this very item.
   - When several fit: one with its key before one with only its id, then the same album and number, then its own, then the closest duration.
   - Rule 6 counts for its old place too. Two songs that stood side by side on an album do not become one while the album is being renamed.
4. **New:** it joins a track with the same `key` or the same MusicBrainz recording, when the durations differ by at most 2 000 ms. When several fit, prefer the same album and number, then a matching recording id, then the same disc and number in this source even if the album name changed, then the closest duration.
5. Otherwise it starts a new track.
6. **A song that comes twice on an album is two songs.** An item never joins a track of which its own source still has another item on the same album, unless both carry the same track number and disc (none counts as disc 1). A missing item reserves its place for this source. Another file from that album can join the track only at a disc and number already held there by this source. This keeps the original file's likes and edits in place if it returns. As soon as one source has the song at two places of an album, the numbers decide for all sources: every place has one track. A track goes where the item goes that has been in it the longest (`joined`), with everything the user did, and the others go to the track of their place. An item without a number gets a track of its own when its source has another one there. When the user wrote different lyrics for two of these tracks, nobody moves. So the order of the scans does not matter. As long as no source has it twice, different numbers mean nothing: editions and taggers differ.
7. **Renamed and moved files.** At the end of a complete scan some items are missing. When nothing is left of a track, and this scan started exactly one track for a single item with the same key, album and duration, that is the same song, also with another number, because taggers rename files by it: they are joined, and the old track stays. When there is more than one candidate, nobody guesses. `missing_since` is the first time an item was not found; later scans do not move it.

**Joining** two tracks keeps what the user did with either: liked when one of them is, the rating and trim of the one that stays or else of the other, plays added up, bookmarks, own lyrics, places in playlists and queues. When the user wrote different lyrics for both in one language, joining by hand answers `Conflict`, and the rules above leave both tracks as they are, each with its items. Joining by hand pins, so it stays that way. A pin of the track that goes is kept.

## What a song shows

- A version keeps everything its source said: the columns, and in `meta_json` the rest of its `KeyedTrack` (sort title, reading, artists and album artist with keys, genres, MusicBrainz id, key).
- `tracks`, `track_artists`, `track_genres` and the row in `tracks_fts` are a copy of the **best version of a source that is switched on**, best as in [01-core](01-core.md#model); when all are missing, the one that was there last. That includes `match_key` and `mbid`, except the key of a track that was split off by hand. A version of a source that is off does not count, not even a downloaded one.
- `Availability` is `Missing` when `missing_since` is set, else `Local` for a source of kind `local`, `Downloaded` when the version's row in `downloads` says `done`, and otherwise `Online`.
- One function renews that copy as a whole, in the transaction that changed something: a version came, went or changed, or a source was switched. So switching a source off brings back what the next one says, down to artists, genres and search, without a scan. Album cover and year follow the album's first visible track.
- `hidden` is set when a track has versions, all of them belong to sources that are off, and the listener has not kept it. Kept means: it is a favourite, or it is in a playlist of kind `manual` that is not itself from a source that is off. Mixes and smart playlists keep nothing, and with `library.keep_when_off` at false nothing is kept. Hidden tracks are in no list, count or search, and come back with everything they had. A kept track without a source, and a track without any version, are not hidden, only faint. The view `track_visibility` says it for one track, and triggers follow likes and playlists.
- `ANALYZE` never runs, so SQLite picks the same plans on every machine and the tests see them. Without statistics it takes `hidden = 0` for a rare value and would start with all songs. Wherever a song is reached by its id, write `+t.hidden = 0`: counting the artists of 50 000 songs took 8.7 s without it and takes 1 ms with it. The test `every_list_is_quick_at_once` finds what was forgotten.
- An album page lists every track that has a version on this album, once, with `album`, `disc_no` and `track_no` of that version, also when a better version from another album plays.

## How likes and ratings travel

`version_state` has a row per version and field. `seen` is what the server said in the last scan, `base` what both sides last agreed on, `base_at` when they last did. Without a base nobody can tell who changed something. Rating 0 means not rated. Servers rarely say when something changed, so their times are not used.

- **The user changes something:** the change and one outbox entry for **every** version whose server knows the field are one transaction. Also when the server should have that value already, because somebody may have changed it there since.
- **An item gets another track** by the rules above or by splitting: its `base` is forgotten, so the next scan unites again and nothing is unliked. `base_at` stays: a scan that looked before it is still too old. Joining keeps both.
- **A server confirms:** when the entry it answers still waits, it goes, and `base` and `base_at` are set, in one transaction. If the app has another value by then, because the item belongs to another track now, `base` is forgotten and only `base_at` set. An answer to an older entry changes nothing. Per item and field one request is under way at a time; the next one waits for the answer or the timeout.
- **After a scan**, for every row this scan has written, and no other: an old `seen` proves nothing. A row cannot be compared while an entry for it waits, or when it was confirmed after the scan began. If there was such a row, the cursor of this scan is not saved, so the next one asks for the same time again. For all others:
  - no `base` yet: unite. A like or rating on either side is kept on both; with two different ratings, the app's one stays;
  - `seen` differs from `base`: it was changed over there. Take it, and send it to the other servers;
  - otherwise, when the app has something else: send that.

So the last thing the user did stays on the screen at every moment, and in the end all sides agree. `songs.py` checks both in 3 000 random orders with late answers and slow scans.

## Repositories

`au-library` computes the match keys (LIB-08); the store only compares them. Matching, store, lyrics and engine all use the types below, so they live in `au_contracts::library` (FND-03).

```rust
pub struct KeyedName { pub name: String, pub key: String }
pub struct KeyedAlbum { pub title: String, pub key: String, pub artist: Option<KeyedName>, pub compilation: bool }
pub struct KeyedTrack { pub remote: RemoteTrack, pub key: String, pub sort_title: String, pub artists: Vec<KeyedName>, pub album: Option<KeyedAlbum>, pub reading: String }
pub struct UpsertStats { pub new_tracks: u32, pub new_versions: u32, pub updated: u32, pub unchanged: u32 }
pub enum StateField { Liked { on: bool }, Rating { stars: Option<u8> } }
pub struct Outgoing { pub version: VersionId, pub source: SourceId, pub item: String, pub field: StateField }     // one outbox entry. Its key: source, item, which field
pub trait LikeHook: MaybeSend + MaybeSync {
    fn outgoing(&self, track: TrackId, field: StateField) -> BoxFut<'_, Result<Vec<Outgoing>, CoreError>>;      // asked before a change is saved, so change and entries are one transaction. An error stops the change
    fn scanned(&self, source: SourceId, items: Vec<String>, began_at: UnixMs) -> BoxFut<'_, Result<bool, CoreError>>;     // after every finished scan, before its cursor is saved. false: do not save it
    fn change<'a>(&'a self, save: BoxFut<'a, Result<(), CoreError>>) -> BoxFut<'a, Result<(), CoreError>> { save }      // runs a change of the user: no scan compares meanwhile, then the servers hear of it
}
pub trait Readings: MaybeSend + MaybeSync {
    fn for_search(&self, text: &str) -> String;    // 夜に駆ける → yoru ni kakeru
    fn annotate(&self, doc: &mut LyricsDoc) {}     // `ruby` and `romanized` of a song text that came without them
}
```

| Type | Main methods |
|---|---|
| `LibraryRepo` | `upsert(source, Vec<KeyedTrack>) -> UpsertStats`, `unchanged(source, items)`, `known(source) -> BTreeMap<String, Stamp>`, `missing(source, items, began_at)`, `expire(before)`, `switched(source)`, `join(keep, merge)`, `split(version)`, `split_with_origin(version) -> (old, new)`, `queue_entries(PlayTarget)` (whole lists in the order they play, without tags), `item_tracks(source, items)`, `track(id)`, `tracks_by_ids(ids)`, `tracks(filter, sort, page)`, `albums(..)`, `album(id)`, `artists(..)`, `artist(id)`, `folder(source, path, page) -> FolderPage`, `find_by_match_key(key)`, `counts()` |
| `SourceRepo` | `list()`, `get(id)`, `add(config, now)`, `update(config)` (another address, user or option forgets the cursor), `cursor(id)`, `scanned(id, cursor, at)`. Switching a source and removing it change songs, so they are in `LibraryRepo`: `set_enabled(source, on)`, `remove_source(source)` |
| `SearchRepo` | `search(text, limit) -> SearchHits`, `reindex(ids)`, `warm()`. Clones share the list in memory; the one of the app belongs to ENG-07, which calls `warm` at the start and after every finished scan |
| `StateRepo` | `set_state(tracks, field, out: Vec<Outgoing>)`, `to_compare(source, items)` (the rows with the app's value and whether an entry waits), `take(version, field, out)` (the server's value into the app, base, and entries for the others), `confirmed(entry, version, field)`: each one transaction. `set_state` and `take` change nothing and answer `Conflict` when a version in `out` belongs to another song by now; then the engine asks the hook again. One that joined the song meanwhile needs nothing: the scan that brought it compares it as a first contact. `record_play`, `history(page)`, `bookmarks..`, `stats(range)` |
| `SettingsRepo` | `get(key)`, `set(key, value)`, `all()`, `presets..`, `eq_profiles..`, `device_profiles..`, `widgets..` |
| `QueueRepo` | `load_all()`, `save_items(queue, items)`, `save_position(queue, ordinal, ms)`, `create`, `rename`, `delete` |
| `PlaylistRepo` | `list`, `items(id, page)`, `create`, `rename`, `delete`, `insert_at`, `remove`, `move_item`, `set_sync` |
| `OutboxRepo` | `push(lane, dedupe_key, source, payload, now)`, `push_in(tx, ..)` for a change and its entry in one transaction, `due(lane, now, limit)`, `succeed(id)`, `fail(id, retry_at) -> FailOutcome`. The payload is the lane's own type; `encode_payload` and `OutboxEntry::payload` add and check the version. `retry_at(now, failures)` has the waiting times |
| `MediaRepo` | `downloads..`, `cache_touch`, `cache_evict(kind, limit)`, `lyrics..`, `art..`, `covers..`, `analysis..` |
