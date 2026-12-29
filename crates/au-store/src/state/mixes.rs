//! Small sets of songs for discovery. Never decode a track's tags or load its versions for a mix.

mod for_you;

pub use for_you::RecommendationCandidate;

use au_contracts::engine::MixKind;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, CoverId, SourceId, TrackId, UnixMs};
use rusqlite::{Row, params, params_from_iter};

use super::{StateRepo, stats::civil_from_days};

const DAY: i64 = 86_400_000;
const PLAYABLE: &str = "EXISTS (SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id
    WHERE v.track_id = t.id AND v.missing_since IS NULL AND s.enabled)";

#[derive(Clone)]
pub struct MixSong {
    pub id: TrackId,
    pub title: String,
    pub cover: Option<CoverId>,
}

fn song(row: &Row<'_>) -> rusqlite::Result<MixSong> {
    Ok(MixSong {
        id: TrackId(row.get(0)?),
        title: row.get(1)?,
        cover: row.get::<_, Option<i64>>(2)?.map(CoverId),
    })
}

/// One indexed range per previous local anniversary. Calculate each midnight separately for daylight saving.
fn anniversaries(today: i64, offset: impl Fn(UnixMs) -> i32) -> Vec<i64> {
    let midnight = |day: i64| {
        let at = day * DAY;
        let guess = at - i64::from(offset(at)) * 60_000;
        at - i64::from(offset(guess)) * 60_000
    };
    let (year, month, date) = civil_from_days(today);
    let mut bounds = Vec::new();
    for ago in 1..=100 {
        // The Gregorian year averages 365.2425 days. Check the exact date, including Feb 29.
        let near = today - i64::from(ago) * 36_524 / 100;
        if let Some(day) = (near - 2..=near + 2).find(|&day| civil_from_days(day) == (year - ago, month, date)) {
            bounds.extend([midnight(day), midnight(day + 1)]);
        }
    }
    bounds
}

impl StateRepo {
    /// Daily lists keep index order. Forgotten songs have a larger pool to rotate through.
    pub async fn daily_songs(
        &self,
        kind: MixKind,
        today: i64,
        offset: impl Fn(UnixMs) -> i32,
    ) -> Result<Vec<MixSong>, CoreError> {
        let mut args = Vec::new();
        let sql = match kind {
            MixKind::RecentlyAdded => format!(
                "SELECT t.id, t.title, t.cover_id FROM tracks t WHERE t.hidden = 0 AND {PLAYABLE}
                 ORDER BY t.added_at DESC, t.id DESC LIMIT 50"
            ),
            MixKind::MostPlayed => format!(
                "SELECT t.id, t.title, t.cover_id FROM tracks t WHERE t.hidden = 0 AND t.play_count > 0
                 AND {PLAYABLE} ORDER BY t.play_count DESC, t.id DESC LIMIT 50"
            ),
            MixKind::ForgottenFavorites => {
                let end = (today - 89) * DAY;
                args.push(end - i64::from(offset(end)) * 60_000);
                format!(
                    "SELECT t.id, t.title, t.cover_id FROM track_state st JOIN tracks t ON t.id = st.track_id
                     WHERE +t.hidden = 0 AND (st.liked OR st.play_count >= 3)
                     AND coalesce(st.last_played_at, t.added_at) < ?1 AND {PLAYABLE}
                     ORDER BY st.track_id LIMIT 200"
                )
            }
            MixKind::OnThisDay => {
                args = anniversaries(today, offset);
                let ranges = vec!["(?, ?)"; args.len() / 2].join(",");
                format!(
                    "WITH dates(lo, hi) AS (VALUES {ranges})
                     SELECT t.id, t.title, t.cover_id FROM dates d CROSS JOIN plays p
                     JOIN tracks t ON t.id = p.track_id WHERE p.started_at >= d.lo AND p.started_at < d.hi
                     AND +t.hidden = 0 AND {PLAYABLE}
                     GROUP BY t.id ORDER BY max(p.started_at) DESC, t.id DESC LIMIT 50"
                )
            }
            _ => return Err(CoreError::new(ErrorCode::Unsupported, "unknown daily mix")),
        };
        self.db
            .read(move |conn| conn.prepare(&sql)?.query_map(params_from_iter(args), song)?.collect())
            .await
    }

    /// Draw one playable library track outside the current queue. Keep the
    /// exclusion list in a single SQL parameter even for very long queues.
    pub async fn random_unplayed(&self, heard: &[TrackId]) -> Result<Vec<TrackId>, CoreError> {
        let excluded = serde_json::to_string(heard)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "could not encode queue history"))?;
        let sql = format!(
            "SELECT t.id FROM tracks t WHERE t.hidden = 0 AND {PLAYABLE}
             AND t.id NOT IN (SELECT value FROM json_each(?1)) ORDER BY random() LIMIT 1"
        );
        self.db
            .read(move |conn| {
                conn.prepare(&sql)?
                    .query_map([excluded], |row| Ok(TrackId(row.get(0)?)))?
                    .collect()
            })
            .await
    }

    /// Only needed when an enabled provider offers similarity. Ask it about its own item.
    pub async fn radio_sources(&self, seed: TrackId) -> Result<Vec<(SourceId, String)>, CoreError> {
        self.db
            .read(move |conn| {
                conn.prepare(
                    "SELECT v.source_id, v.item FROM track_versions v JOIN sources s ON s.id = v.source_id
                 WHERE v.track_id = ?1 AND s.enabled AND v.missing_since IS NULL ORDER BY s.priority DESC, v.id",
                )?
                .query_map([seed.0], |row| Ok((SourceId(row.get(0)?), row.get(1)?)))?
                .collect()
            })
            .await
    }
}

/// Seed and history supply the artist window even when neither is in the candidate pools.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pool {
    Seed,
    Server,
    Artist,
    Genre,
    Together,
    Other,
    History,
}

pub struct Candidate {
    pub song: MixSong,
    pub artists: Vec<ArtistId>,
    pub pool: Pool,
}

impl StateRepo {
    /// The links are read in bounded groups. There is no reverse index on genres, so scan just the narrow link
    /// table once, stopping early for common genres. The fallback also works without any credits or genre tags.
    pub async fn radio_candidates(
        &self,
        seed: TrackId,
        server: Option<(SourceId, Vec<String>)>,
        history: &[TrackId],
        pivot: i64,
    ) -> Result<Vec<Candidate>, CoreError> {
        let (source, items) = server.map_or((None, vec![]), |(source, items)| (Some(source.0), items));
        let invalid = |_| CoreError::new(ErrorCode::Internal, "could not encode radio inputs");
        let items = serde_json::to_string(&items).map_err(invalid)?;
        let history = serde_json::to_string(history).map_err(invalid)?;
        let sql = format!(
            "WITH
             same_artist AS (
               SELECT track_id FROM track_artists WHERE artist_id IN
                 (SELECT artist_id FROM track_artists WHERE track_id = ?1) LIMIT 128
             ),
             same_genre AS (
               SELECT track_id FROM track_genres WHERE EXISTS (SELECT 1 FROM track_genres WHERE track_id = ?1)
                 AND genre_id IN
                 (SELECT genre_id FROM track_genres WHERE track_id = ?1) LIMIT 256
             ),
             recent AS (
               SELECT track_id, started_at FROM plays ORDER BY started_at DESC, id DESC LIMIT 2048
             ),
             together AS (
               SELECT p.track_id FROM (SELECT started_at FROM recent WHERE track_id = ?1 LIMIT 16) r
               CROSS JOIN plays p WHERE p.started_at BETWEEN r.started_at - 900000 AND r.started_at + 900000
               AND (p.completed OR p.played_ms >= 20000) LIMIT 128
             ),
             cut AS (SELECT ?5 % (1 + coalesce(max(id), 0)) AS pivot FROM tracks),
             later AS (SELECT t.id FROM tracks t WHERE t.id >= (SELECT pivot FROM cut) AND +t.hidden = 0 ORDER BY t.id LIMIT 256),
             earlier AS (SELECT t.id FROM tracks t WHERE t.id < (SELECT pivot FROM cut) AND +t.hidden = 0 ORDER BY t.id LIMIT 256),
             choices(id, pool, rank) AS (
               SELECT ?1, 0, 0
               UNION ALL SELECT v.track_id, 1, j.key FROM json_each(?2) j CROSS JOIN track_versions v
                  WHERE v.source_id = ?3 AND v.item = j.value AND v.missing_since IS NULL
               UNION ALL SELECT track_id, 2, 0 FROM same_artist
               UNION ALL SELECT track_id, 3, 0 FROM same_genre
               UNION ALL SELECT track_id, 4, 0 FROM together
               UNION ALL SELECT id, 5, 0 FROM later
               UNION ALL SELECT id, 5, 0 FROM earlier
               UNION ALL SELECT value, 6, 0 FROM json_each(?4)
             ),
             distinct_choices AS (SELECT id, min(pool) AS pool, max(rank) AS rank FROM choices GROUP BY id)
             SELECT t.id, t.title, t.cover_id, c.pool, a.artist_id
             FROM distinct_choices c JOIN tracks t ON t.id = c.id
             LEFT JOIN track_artists a ON a.track_id = t.id
             WHERE +t.hidden = 0 AND (c.pool = 6 OR {PLAYABLE})
             ORDER BY c.pool, c.rank, t.id, a.position"
        );
        self.db
            .read(move |conn| {
                let mut statement = conn.prepare(&sql)?;
                let mut rows = statement.query(params![seed.0, items, source, history, pivot])?;
                let mut result: Vec<Candidate> = Vec::new();
                while let Some(row) = rows.next()? {
                    let id = TrackId(row.get(0)?);
                    if result.last().is_none_or(|c| c.song.id != id) {
                        let pool = match row.get::<_, i32>(3)? {
                            0 => Pool::Seed,
                            1 => Pool::Server,
                            2 => Pool::Artist,
                            3 => Pool::Genre,
                            4 => Pool::Together,
                            5 => Pool::Other,
                            _ => Pool::History,
                        };
                        result.push(Candidate {
                            song: song(row)?,
                            artists: Vec::new(),
                            pool,
                        });
                    }
                    if let Some(artist) = row.get::<_, Option<i64>>(4)?
                        && let Some(entry) = result.last_mut()
                    {
                        entry.artists.push(ArtistId(artist));
                    }
                }
                Ok(result)
            })
            .await
    }
}
