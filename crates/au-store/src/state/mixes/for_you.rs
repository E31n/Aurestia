//! Local listening signals and a daily sample, without loading entire tracks or consulting providers.

use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, TrackId, UnixMs};

use super::{MixSong, PLAYABLE, StateRepo, song};

pub struct RecommendationCandidate {
    pub song: MixSong,
    pub album: Option<AlbumId>,
    pub artists: Vec<ArtistId>,
    pub genres: Vec<i64>,
    pub liked: bool,
    pub rating: Option<u8>,
    pub plays: u32,
    pub skips: u32,
    pub last_played: Option<UnixMs>,
}

impl StateRepo {
    /// Draw from both recent and long-term favourites. Also sample across the library by row id so
    /// older albums and songs without tags have a way in, even before the first play.
    pub async fn recommendation_candidates(&self, pivot: i64) -> Result<Vec<RecommendationCandidate>, CoreError> {
        let sql = format!(
            "WITH
             recent AS (
               SELECT id FROM tracks WHERE hidden = 0 AND last_played_at IS NOT NULL
               ORDER BY last_played_at DESC, id DESC LIMIT 96
             ),
             popular AS (
               SELECT id FROM tracks WHERE hidden = 0 AND play_count > 0 ORDER BY play_count DESC, id DESC LIMIT 64
             ),
             favourites AS (
               SELECT track_id FROM track_state WHERE liked ORDER BY liked_at DESC, track_id DESC LIMIT 96
             ),
             rated AS (
               SELECT id FROM tracks WHERE hidden = 0 AND rating >= 4 ORDER BY rating DESC, id DESC LIMIT 64
             ),
             history(id) AS (
               SELECT id FROM recent UNION SELECT id FROM popular
               UNION SELECT track_id FROM favourites UNION SELECT id FROM rated
             ),
             seeds AS (
               SELECT t.id FROM history h JOIN tracks t ON t.id = h.id
               WHERE +t.hidden = 0 AND (t.liked OR t.rating >= 4 OR t.play_count > t.skip_count) AND {PLAYABLE}
             ),
             related_artists AS (
               SELECT track_id FROM track_artists WHERE artist_id IN
                 (SELECT artist_id FROM track_artists WHERE track_id IN (SELECT id FROM seeds)) LIMIT 256
             ),
             genres_of_seeds AS (
               SELECT genre_id FROM track_genres WHERE track_id IN (SELECT id FROM seeds)
             ),
             related_genres AS (
               SELECT track_id FROM track_genres WHERE EXISTS (SELECT 1 FROM genres_of_seeds)
                 AND genre_id IN (SELECT genre_id FROM genres_of_seeds) LIMIT 256
             ),
             additions AS (
               SELECT id FROM tracks WHERE hidden = 0 ORDER BY added_at DESC, id DESC LIMIT 96
             ),
             cut AS (SELECT ?1 % (1 + coalesce(max(id), 0)) AS pivot FROM tracks),
             later AS (
               SELECT t.id FROM tracks t WHERE t.id >= (SELECT pivot FROM cut) AND +t.hidden = 0 AND {PLAYABLE}
               ORDER BY t.id LIMIT 192
             ),
             earlier AS (
               SELECT t.id FROM tracks t WHERE t.id < (SELECT pivot FROM cut) AND +t.hidden = 0 AND {PLAYABLE}
               ORDER BY t.id DESC LIMIT 192
             ),
             choices(id) AS (
               SELECT id FROM history UNION SELECT track_id FROM related_artists
               UNION SELECT track_id FROM related_genres
               UNION SELECT id FROM additions UNION SELECT id FROM later UNION SELECT id FROM earlier
             )
             SELECT t.id, t.title, t.cover_id, t.album_id, t.liked, t.rating, t.play_count, t.skip_count,
                    t.last_played_at, a.artist_id, g.genre_id
             FROM choices c JOIN tracks t ON t.id = c.id
             LEFT JOIN track_artists a ON a.track_id = t.id
             LEFT JOIN track_genres g ON g.track_id = t.id
             WHERE +t.hidden = 0 AND {PLAYABLE}
             ORDER BY t.id, a.position, g.genre_id"
        );
        self.db
            .read(move |conn| {
                let mut statement = conn.prepare(&sql)?;
                let mut rows = statement.query([pivot])?;
                let mut result: Vec<RecommendationCandidate> = Vec::new();
                while let Some(row) = rows.next()? {
                    let id = TrackId(row.get(0)?);
                    if result.last().is_none_or(|c| c.song.id != id) {
                        result.push(RecommendationCandidate {
                            song: song(row)?,
                            album: row.get::<_, Option<i64>>(3)?.map(AlbumId),
                            artists: Vec::new(),
                            genres: Vec::new(),
                            liked: row.get(4)?,
                            rating: row.get(5)?,
                            plays: row.get(6)?,
                            skips: row.get(7)?,
                            last_played: row.get(8)?,
                        });
                    }
                    if let Some(entry) = result.last_mut() {
                        if let Some(artist) = row.get::<_, Option<i64>>(9)?.map(ArtistId)
                            && !entry.artists.contains(&artist)
                        {
                            entry.artists.push(artist);
                        }
                        if let Some(genre) = row.get::<_, Option<i64>>(10)?
                            && !entry.genres.contains(&genre)
                        {
                            entry.genres.push(genre);
                        }
                    }
                }
                Ok(result)
            })
            .await
    }
}
