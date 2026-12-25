-- Covers found online belong to an album or song key, so a rescan keeps them.
-- A row with no cover_id remembers that a search found nothing, until searched_at is old enough.
CREATE TABLE found_covers (
    match_key TEXT PRIMARY KEY,
    cover_id INTEGER REFERENCES covers(id) ON DELETE CASCADE,
    searched_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX found_covers_cover ON found_covers(cover_id) WHERE cover_id IS NOT NULL;

-- SQLite's UNIQUE(source_id, cover_key) does not compare two NULL source ids.
CREATE UNIQUE INDEX covers_found_key ON covers(cover_key) WHERE source_id IS NULL;
