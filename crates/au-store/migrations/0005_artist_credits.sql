-- A page can contain every artist in a large library. Keep their credit rows
-- together so that reading it does not require two lookups per song.
CREATE TABLE artist_credits (
    track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    artist_id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    cover_id INTEGER REFERENCES covers(id) ON DELETE SET NULL,
    album_id INTEGER
) STRICT;
CREATE INDEX credits_cover_fk ON artist_credits(cover_id) WHERE cover_id IS NOT NULL;
CREATE INDEX credits_by_track ON artist_credits(track_id);
CREATE INDEX credits_by_artist ON artist_credits(artist_id, track_id);
CREATE INDEX credits_by_album ON artist_credits(artist_id, album_id) WHERE album_id IS NOT NULL;
CREATE INDEX credits_by_cover ON artist_credits(artist_id, position, track_id, cover_id) WHERE cover_id IS NOT NULL;

-- A song the listener has kept after removing its last source still counts.
CREATE VIEW visible_credits AS
SELECT ta.track_id, ta.artist_id, ta.position, t.cover_id, v.album_id
FROM track_artists ta
JOIN tracks t ON t.id = ta.track_id AND +t.hidden = 0
LEFT JOIN track_versions v ON v.track_id = ta.track_id
  AND EXISTS (SELECT 1 FROM sources s WHERE s.id = v.source_id AND s.enabled);

INSERT INTO artist_credits SELECT * FROM visible_credits;

-- Read a page in album order without sorting all of its versions. Include the
-- source so disabled versions can be excluded without fetching the metadata.
CREATE INDEX album_page_versions ON track_versions(
    album_id, (missing_since IS NOT NULL), ifnull(disc_no, 1),
    (track_no IS NULL), track_no, track_id, id, source_id
) WHERE album_id IS NOT NULL;
