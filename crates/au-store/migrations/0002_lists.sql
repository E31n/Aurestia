-- Sort keys and state that lists read straight from an index.
ALTER TABLE tracks ADD COLUMN artist_sort TEXT NOT NULL DEFAULT '';
ALTER TABLE tracks ADD COLUMN album_sort TEXT NOT NULL DEFAULT '';
ALTER TABLE tracks ADD COLUMN liked INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tracks ADD COLUMN rating INTEGER;
ALTER TABLE tracks ADD COLUMN play_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tracks ADD COLUMN skip_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tracks ADD COLUMN last_played_at INTEGER;
ALTER TABLE albums ADD COLUMN artist_sort TEXT NOT NULL DEFAULT '';

CREATE TRIGGER track_state_sync_insert AFTER INSERT ON track_state BEGIN
  UPDATE tracks SET liked = NEW.liked, rating = NEW.rating, play_count = NEW.play_count,
    skip_count = NEW.skip_count, last_played_at = NEW.last_played_at WHERE id = NEW.track_id;
END;
CREATE TRIGGER track_state_sync_update AFTER UPDATE ON track_state BEGIN
  UPDATE tracks SET liked = NEW.liked, rating = NEW.rating, play_count = NEW.play_count,
    skip_count = NEW.skip_count, last_played_at = NEW.last_played_at WHERE id = NEW.track_id;
END;
CREATE TRIGGER track_state_sync_delete AFTER DELETE ON track_state BEGIN
  UPDATE tracks SET liked = 0, rating = NULL, play_count = 0, skip_count = 0, last_played_at = NULL
    WHERE id = OLD.track_id;
END;

CREATE INDEX tracks_sort_artist ON tracks(hidden, artist_sort, id);
CREATE INDEX tracks_sort_album ON tracks(hidden, album_sort, id);
CREATE INDEX tracks_sort_added ON tracks(hidden, added_at, id);
CREATE INDEX tracks_sort_played ON tracks(hidden, last_played_at, id);
CREATE INDEX tracks_sort_plays ON tracks(hidden, play_count, id);
CREATE INDEX tracks_sort_duration ON tracks(hidden, duration_ms, id);
CREATE INDEX tracks_sort_rating ON tracks(hidden, rating, id);

CREATE INDEX albums_sort_title ON albums(sort_title, id);
CREATE INDEX albums_sort_artist ON albums(artist_sort, id);
CREATE INDEX albums_sort_year ON albums(year, id);
CREATE INDEX albums_sort_added ON albums(added_at, id);
CREATE INDEX albums_artist ON albums(artist_id);

CREATE INDEX artists_sort ON artists(sort_name, id);

CREATE INDEX track_versions_source ON track_versions(source_id, track_id);
CREATE INDEX track_versions_folder ON track_versions(source_id, ltrim(replace(path, '\', '/'), '/'), id);
