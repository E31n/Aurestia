-- A song whose sources are all switched off is hidden, unless the listener has made it their own: it is a favourite,
-- or it is in a playlist they made. A playlist that comes from a switched-off source keeps nothing, and neither does
-- a mix the app has put together. With the setting `library.keep_when_off` at false nothing is kept.
CREATE VIEW track_visibility AS
SELECT t.id AS track_id,
  EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id = t.id)
  AND NOT EXISTS(SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled WHERE v.track_id = t.id)
  AND (EXISTS(SELECT 1 FROM settings WHERE key = 'library.keep_when_off' AND value_json = 'false')
    OR NOT EXISTS(SELECT 1 FROM track_state st WHERE st.track_id = t.id AND st.liked)
    AND NOT EXISTS(SELECT 1 FROM playlist_items i JOIN playlists p ON p.id = i.playlist_id AND p.kind = 'manual'
      LEFT JOIN sources o ON o.id = p.source_id WHERE i.track_id = t.id AND (o.id IS NULL OR o.enabled))) AS hidden
FROM tracks t;

CREATE INDEX playlist_items_track ON playlist_items(track_id);
CREATE INDEX tracks_hidden ON tracks(id) WHERE hidden;

CREATE TRIGGER track_kept_liked AFTER INSERT ON track_state WHEN NEW.liked BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = NEW.track_id)
    WHERE id = NEW.track_id AND hidden;
END;
CREATE TRIGGER track_kept_like_changed AFTER UPDATE OF liked ON track_state WHEN NEW.liked <> OLD.liked BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = NEW.track_id) WHERE id = NEW.track_id;
END;
CREATE TRIGGER track_kept_like_gone AFTER DELETE ON track_state WHEN OLD.liked BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = OLD.track_id) WHERE id = OLD.track_id;
END;
CREATE TRIGGER track_kept_listed AFTER INSERT ON playlist_items BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = NEW.track_id)
    WHERE id = NEW.track_id AND hidden;
END;
CREATE TRIGGER track_kept_unlisted AFTER DELETE ON playlist_items BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = OLD.track_id)
    WHERE id = OLD.track_id AND NOT hidden;
END;
CREATE TRIGGER track_kept_setting AFTER INSERT ON settings WHEN NEW.key = 'library.keep_when_off' BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = tracks.id)
    WHERE hidden <> (SELECT hidden FROM track_visibility WHERE track_id = tracks.id);
END;
CREATE TRIGGER track_kept_setting_changed AFTER UPDATE OF value_json ON settings
  WHEN NEW.key = 'library.keep_when_off' AND NEW.value_json <> OLD.value_json BEGIN
  UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = tracks.id)
    WHERE hidden <> (SELECT hidden FROM track_visibility WHERE track_id = tracks.id);
END;
-- The credits of artists only count songs that can be seen.
CREATE TRIGGER track_visibility_credits AFTER UPDATE OF hidden ON tracks WHEN NEW.hidden <> OLD.hidden BEGIN
  DELETE FROM artist_credits WHERE track_id = NEW.id;
  INSERT INTO artist_credits SELECT * FROM visible_credits WHERE track_id = NEW.id;
END;

UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = tracks.id)
  WHERE hidden <> (SELECT hidden FROM track_visibility WHERE track_id = tracks.id);
