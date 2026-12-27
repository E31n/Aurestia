ALTER TABLE playlists ADD COLUMN first_cover INTEGER NOT NULL DEFAULT 0;

-- The imported image is durable. The normal cover cache can evict every thumbnail.
CREATE TABLE playlist_pictures (
    cover_id INTEGER PRIMARY KEY REFERENCES covers(id) ON DELETE CASCADE,
    jpeg BLOB NOT NULL
) STRICT;

-- Each import owns a fresh cover id so a replaced image cannot hit stale caches.
CREATE TRIGGER playlist_picture_replaced AFTER UPDATE OF cover_id ON playlists
WHEN OLD.cover_id IS NOT NEW.cover_id
BEGIN
    DELETE FROM covers WHERE id = OLD.cover_id AND id IN (SELECT cover_id FROM playlist_pictures);
END;

CREATE TRIGGER playlist_picture_deleted AFTER DELETE ON playlists
BEGIN
    DELETE FROM covers WHERE id = OLD.cover_id AND id IN (SELECT cover_id FROM playlist_pictures);
END;
