//! Turning the best candidates into the answer, with full rows from the database.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use au_contracts::engine::{LyricHit, SearchHits};
use au_contracts::ids::{AlbumId, ArtistId, PlaylistId, TrackId};
use au_contracts::model::Track;
use nucleo_matcher::{Config, Matcher};
use rusqlite::{Connection, params_from_iter};

use super::entities::{
    read_album_labels, read_albums, read_artist_labels, read_artists, read_playlist_labels, read_playlists,
    read_relations,
};
use super::index::Candidate;
use super::lyrics::{best_lyric_line, parse_lyric_lines};
use super::query::{Query, score_text};
use super::read::{as_u32, placeholders, read_tracks};

pub(super) fn build_hits(
    conn: &Connection,
    query: &Query,
    track_ids: &[TrackId],
    derive: &[Candidate],
    lyric_ids: &[TrackId],
    limit: usize,
) -> rusqlite::Result<SearchHits> {
    let mut matcher = Matcher::new(Config::DEFAULT);
    let plans = lyric_plans(conn, query, lyric_ids, limit, &mut matcher)?;

    let mut all_ids: Vec<TrackId> = track_ids.to_vec();
    for plan in &plans {
        if !all_ids.contains(&plan.track_id) {
            all_ids.push(plan.track_id);
        }
    }
    let tracks = read_tracks(conn, &all_ids)?;
    let track_map: HashMap<i64, Track> = tracks.into_iter().map(|track| (track.id.0, track)).collect();
    let mut hits = SearchHits::default();
    for id in track_ids {
        if let Some(track) = track_map.get(&id.0) {
            hits.tracks.push(track.clone());
        }
    }
    for plan in plans {
        if let Some(track) = track_map.get(&plan.track_id.0) {
            hits.lyrics.push(LyricHit {
                track: track.clone(),
                line: plan.line,
                start_ms: plan.start_ms,
            });
        }
    }

    if !derive.is_empty() {
        let derive_ids: Vec<TrackId> = derive.iter().map(|candidate| candidate.id).collect();
        let (album_links, artist_links) = read_relations(conn, &derive_ids)?;
        let popularity: HashMap<i64, (u32, bool)> = derive
            .iter()
            .map(|candidate| (candidate.id.0, (candidate.play_count, candidate.liked)))
            .collect();

        let mut album_pop: HashMap<i64, (u32, bool)> = HashMap::new();
        for &(track_id, album_id) in &album_links {
            let (play, liked) = popularity.get(&track_id).copied().unwrap_or((0, false));
            let entry = album_pop.entry(album_id).or_insert((0, false));
            entry.0 = entry.0.saturating_add(play);
            entry.1 |= liked;
        }
        let mut album_candidates: Vec<ScoredLabel> = Vec::new();
        if !album_pop.is_empty() {
            let album_ids: Vec<i64> = album_pop.keys().copied().collect();
            for (id, title, artist_name) in read_album_labels(conn, &album_ids)? {
                if let Some(score) = score_text(query, &title, &artist_name, &mut matcher) {
                    let (play_count, liked) = album_pop.get(&id).copied().unwrap_or((0, false));
                    album_candidates.push(ScoredLabel {
                        id,
                        score,
                        play_count,
                        liked,
                        tie: 0,
                    });
                }
            }
        }
        sort_labels(&mut album_candidates);
        album_candidates.truncate(limit);
        let selected: Vec<AlbumId> = album_candidates.iter().map(|candidate| AlbumId(candidate.id)).collect();
        hits.albums = read_albums(conn, &selected)?;

        let mut artist_pop: HashMap<i64, (u32, bool)> = HashMap::new();
        for &(track_id, artist_id) in &artist_links {
            let (play, liked) = popularity.get(&track_id).copied().unwrap_or((0, false));
            let entry = artist_pop.entry(artist_id).or_insert((0, false));
            entry.0 = entry.0.saturating_add(play);
            entry.1 |= liked;
        }
        let mut artist_candidates: Vec<ScoredLabel> = Vec::new();
        if !artist_pop.is_empty() {
            let artist_ids: Vec<i64> = artist_pop.keys().copied().collect();
            for (id, name) in read_artist_labels(conn, &artist_ids)? {
                if let Some(score) = score_text(query, &name, "", &mut matcher) {
                    let (play_count, liked) = artist_pop.get(&id).copied().unwrap_or((0, false));
                    artist_candidates.push(ScoredLabel {
                        id,
                        score,
                        play_count,
                        liked,
                        tie: 0,
                    });
                }
            }
        }
        sort_labels(&mut artist_candidates);
        artist_candidates.truncate(limit);
        let selected: Vec<ArtistId> = artist_candidates
            .iter()
            .map(|candidate| ArtistId(candidate.id))
            .collect();
        hits.artists = read_artists(conn, &selected)?;
    }

    let mut playlist_candidates: Vec<ScoredLabel> = Vec::new();
    for (id, name, updated_at) in read_playlist_labels(conn)? {
        if let Some(score) = score_text(query, &name, "", &mut matcher) {
            playlist_candidates.push(ScoredLabel {
                id,
                score,
                play_count: 0,
                liked: false,
                tie: updated_at,
            });
        }
    }
    sort_labels(&mut playlist_candidates);
    playlist_candidates.truncate(limit);
    let selected: Vec<PlaylistId> = playlist_candidates
        .iter()
        .map(|candidate| PlaylistId(candidate.id))
        .collect();
    hits.playlists = read_playlists(conn, &selected)?;

    Ok(hits)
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
         WHERE t.hidden = 0 AND l.track_id IN ({marks}) \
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

#[derive(Clone, Copy)]
struct ScoredLabel {
    id: i64,
    score: u32,
    play_count: u32,
    liked: bool,
    tie: i64,
}

fn sort_labels(labels: &mut [ScoredLabel]) {
    labels.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.play_count.cmp(&a.play_count))
            .then_with(|| b.liked.cmp(&a.liked))
            .then_with(|| b.tie.cmp(&a.tie))
            .then_with(|| a.id.cmp(&b.id))
    });
}
