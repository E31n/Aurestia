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
