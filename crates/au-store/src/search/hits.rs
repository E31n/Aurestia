//! Turning the best candidates into the answer, with full rows from the database.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use au_contracts::engine::{LyricHit, SearchHits};
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use nucleo_matcher::{Config, Matcher};
use rusqlite::{Connection, params_from_iter};

use super::entities::{read_album_names, read_artist_names, read_links, read_playlist_names};
use super::index::Candidate;
use super::lyrics::{best_lyric_line, parse_lyric_lines};
use super::query::{Query, score_text};
use super::read::{as_u32, placeholders};
use crate::library::{load_albums, load_artists, load_tracks};
use crate::playlists::load_playlists;

/// The answer from the `best` songs, best first, and from the songs whose lyrics have the words. Albums and artists are
/// those of the best songs, so they are found by the same words.
pub(super) fn build_hits(
    conn: &Connection,
    query: &Query,
    best: &[Candidate],
    lyric_ids: &[TrackId],
    limit: usize,
) -> rusqlite::Result<SearchHits> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut hits = SearchHits::default();

    let ids: Vec<i64> = best.iter().map(|candidate| candidate.id.0).collect();
    let links = read_links(conn, &ids)?;
    // A song may have been hidden since the list in memory was filled.
    let shown: Vec<i64> = ids
        .into_iter()
        .filter(|id| links.albums.contains_key(id))
        .take(limit)
        .collect();
    let lines = lyric_plans(conn, query, lyric_ids, limit, &mut matcher)?;
    let wanted: Vec<i64> = shown
        .iter()
        .copied()
        .chain(lines.iter().map(|line| line.track_id.0))
        .collect();
    let tracks: HashMap<i64, Track> = load_tracks(conn, &wanted)?
        .into_iter()
        .map(|track| (track.id.0, track))
        .collect();
    hits.tracks = shown.iter().filter_map(|id| tracks.get(id).cloned()).collect();
    hits.lyrics = lines
        .into_iter()
        .filter_map(|plan| {
            Some(LyricHit {
                track: tracks.get(&plan.track_id.0)?.clone(),
                line: plan.line,
                start_ms: plan.start_ms,
            })
        })
        .collect();

    let mut albums: HashMap<i64, Popularity> = HashMap::new();
    let mut artists: HashMap<i64, Popularity> = HashMap::new();
    let by_id: HashMap<i64, &Candidate> = best.iter().map(|candidate| (candidate.id.0, candidate)).collect();
    for (track, album) in &links.albums {
        if let (Some(album), Some(song)) = (album, by_id.get(track)) {
            albums.entry(*album).or_default().add(song);
        }
    }
    for (track, artist) in &links.artists {
        if let Some(song) = by_id.get(track).filter(|_| links.albums.contains_key(track)) {
            artists.entry(*artist).or_default().add(song);
        }
    }

    let mut found = Vec::new();
    for (id, title, artist) in read_album_names(conn, &albums.keys().copied().collect::<Vec<_>>())? {
        if let Some(score) = score_text(query, &title, &artist, &mut matcher) {
            let popularity = albums.get(&id).copied().unwrap_or_default();
            found.push(Named {
                score,
                popularity,
                changed_at: 0,
                id,
            });
        }
    }
    hits.albums = load_albums(conn, &best_of(found, limit))?;

    let mut found = Vec::new();
    for (id, name) in read_artist_names(conn, &artists.keys().copied().collect::<Vec<_>>())? {
        if let Some(score) = score_text(query, &name, "", &mut matcher) {
            let popularity = artists.get(&id).copied().unwrap_or_default();
            found.push(Named {
                score,
                popularity,
                changed_at: 0,
                id,
            });
        }
    }
    hits.artists = load_artists(conn, &best_of(found, limit))?;

    let mut found = Vec::new();
    for (id, name, changed_at) in read_playlist_names(conn)? {
        if let Some(score) = score_text(query, &name, "", &mut matcher) {
            found.push(Named {
                score,
                popularity: Popularity::default(),
                changed_at,
                id,
            });
        }
    }
    hits.playlists = load_playlists(conn, &best_of(found, limit))?;

    Ok(hits)
}

/// How much the found songs of an album or artist are heard.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Popularity {
    plays: u32,
    liked: bool,
}

impl Popularity {
    fn add(&mut self, song: &Candidate) {
        self.plays = self.plays.saturating_add(song.play_count);
        self.liked |= song.liked;
    }
}

/// An album, artist or playlist whose name fits.
struct Named {
    score: u32,
    popularity: Popularity,
    changed_at: i64,
    id: i64,
}

fn best_of(mut found: Vec<Named>, limit: usize) -> Vec<i64> {
    found.sort_by_key(|named| (Reverse((named.score, named.popularity, named.changed_at)), named.id));
    found.iter().take(limit).map(|named| named.id).collect()
}

struct LyricPlan {
    track_id: TrackId,
    line: String,
    start_ms: Option<u32>,
    rank: Candidate,
}

fn lyric_plans(
    conn: &Connection,
    query: &Query,
    lyric_ids: &[TrackId],
    limit: usize,
    matcher: &mut Matcher,
) -> rusqlite::Result<Vec<LyricPlan>> {
    if lyric_ids.is_empty() {
        return Ok(Vec::new());
    }
    let marks = placeholders(lyric_ids.len());
    let sql = format!(
        "SELECT l.track_id, l.body, COALESCE(ts.play_count, 0), COALESCE(ts.liked, 0) \
         FROM lyrics l JOIN tracks t ON t.id = l.track_id LEFT JOIN track_state ts ON ts.track_id = l.track_id \
         WHERE +t.hidden = 0 AND l.track_id IN ({marks}) \
         ORDER BY l.track_id, l.chosen DESC, l.fetched_at DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(lyric_ids.iter().map(|id| id.0)))?;
    let mut seen: HashSet<i64> = HashSet::new();
    let mut plans = Vec::new();
    while let Some(row) = rows.next()? {
        let track_id: i64 = row.get(0)?;
        if !seen.insert(track_id) {
            continue;
        }
        let body: String = row.get(1)?;
        let play_count = as_u32(row.get::<_, i64>(2)?);
        let liked = row.get::<_, i64>(3)? != 0;
        let lines = parse_lyric_lines(&body);
        if let Some((line, start_ms, score)) = best_lyric_line(query, &lines, matcher) {
            plans.push(LyricPlan {
                track_id: TrackId(track_id),
                line,
                start_ms,
                rank: Candidate {
                    id: TrackId(track_id),
                    score,
                    play_count,
                    liked,
                },
            });
        }
    }
    plans.sort_by_key(|plan| Reverse(plan.rank));
    plans.truncate(limit);
    Ok(plans)
}
