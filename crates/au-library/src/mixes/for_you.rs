//! A finite, on-device mix. The same local day and library state produce the same card and play order.

use std::collections::BTreeMap;

use au_contracts::error::CoreError;
use au_store::state::StateRepo;
use au_store::state::mixes::{MixSong, RecommendationCandidate as Candidate};
use fastrand::Rng;

use super::Context;

const DAY: i64 = 86_400_000;
const LENGTH: usize = 24;

fn avoid(track: &Candidate) -> bool {
    track.skips > track.plays || track.rating.is_some_and(|stars| stars <= 2)
}

// Cap repeat plays so one well-worn track can't outweigh a whole library of likes.
fn preference(track: &Candidate) -> i32 {
    let rating = i32::from(track.rating.unwrap_or(3)) - 3;
    let weight =
        8 * i32::from(track.liked) + 3 * rating + 4 * track.plays.min(3) as i32 - 4 * track.skips.min(4) as i32;
    // Old plays or a like shouldn't turn a rejected track into a positive influence.
    if avoid(track) { weight.min(0) } else { weight }
}

fn strongest<K: Ord>(keys: &[K], scores: &BTreeMap<K, i32>) -> i32 {
    keys.iter()
        .filter_map(|key| scores.get(key))
        .copied()
        .max()
        .unwrap_or(0)
}

fn repeats_artist(track: &Candidate, other: &Candidate) -> bool {
    track.artists.iter().any(|artist| other.artists.contains(artist))
}

struct Ranked<'a> {
    track: &'a Candidate,
    avoid: bool,
    recent: bool,
    discovery: bool,
    score: i32,
    rotating: bool,
}

// Move a half-pool window through a stable shuffle. Advance slightly less than half
// for larger even pools so we don't just alternate between two fixed sets forever.
fn rotate(ranked: &mut [Ranked<'_>], today: i64) {
    let n = ranked.len();
    if n < 2 {
        return;
    }
    Rng::with_seed(0).shuffle(ranked);
    let stride = n / 2 - usize::from(n >= 4 && n.is_multiple_of(2));
    let start = today.rem_euclid(n as i64) as usize * stride % n;
    ranked.rotate_left(start);
    for entry in &mut ranked[..n.div_ceil(2)] {
        entry.rotating = true;
    }
}

pub(super) async fn select(cx: &Context<'_>, today: i64) -> Result<(Option<String>, Vec<MixSong>), CoreError> {
    let mut rng = Rng::with_seed(today as u64);
    let tracks = StateRepo::new(cx.db.clone())
        .recommendation_candidates(rng.i64(0..i64::MAX))
        .await?;
    let mut artists = BTreeMap::new();
    let mut genres = BTreeMap::new();
    for track in &tracks {
        let weight = preference(track);
        for artist in &track.artists {
            *artists.entry(*artist).or_default() += weight;
        }
        for genre in &track.genres {
            *genres.entry(*genre).or_default() += weight;
        }
    }

    // Prefer a discovery over a recent play. Keep recent and frequently skipped tracks as
    // fallbacks so listening through a small collection doesn't leave an empty card.
    let yesterday = (today - 1) * DAY;
    let cutoff = yesterday - i64::from(cx.platform.utc_offset_min(yesterday)) * 60_000;
    let mut ranked: Vec<_> = tracks
        .iter()
        .map(|track| {
            let recent = track.last_played.is_some_and(|at| at >= cutoff);
            let affinity =
                2 * strongest(&track.artists, &artists).clamp(-4, 10) + strongest(&track.genres, &genres).clamp(-2, 8);
            let discovery = track.plays == 0
                && track.skips == 0
                && track.last_played.is_none()
                && !track.liked
                && track.rating.is_none();
            Ranked {
                track,
                avoid: avoid(track),
                recent,
                discovery,
                score: preference(track) + affinity + 4 * i32::from(discovery),
                rotating: false,
            }
        })
        .collect();
    rotate(&mut ranked, today);
    // Break ties independently of the rotation, including a completely cold start.
    rng.shuffle(&mut ranked);

    let length = LENGTH.min(ranked.len().div_ceil(2));
    let mut picks: Vec<&Candidate> = Vec::with_capacity(length);
    while picks.len() < length {
        // Every four picks, let one strong personal match compete across the full pool
        // and reserve one place for a discovery. All songs remain available as fallbacks.
        let personal = picks.len() % 4 == 1;
        let explore = picks.len() % 4 == 3;
        let best = ranked.iter().enumerate().max_by_key(|(_, entry)| {
            let track = entry.track;
            let mut window = picks.iter().rev().take(3);
            let gap = window
                .clone()
                .position(|other| repeats_artist(track, other))
                .unwrap_or(3);
            let album = track.album.is_some() && window.any(|other| other.album == track.album);
            (
                !entry.avoid,
                !entry.recent,
                gap,
                explore && entry.discovery,
                !personal && entry.rotating,
                entry.score - 12 * i32::from(album),
            )
        });
        let Some((index, _)) = best else {
            break;
        };
        picks.push(ranked.swap_remove(index).track);
    }
    // Name an actual influence, never an arbitrary cold-start pick.
    let because = tracks
        .iter()
        .filter(|track| preference(track) > 0 && !track.song.title.trim().is_empty())
        .filter(|track| {
            picks.iter().any(|pick| {
                track.song.id == pick.song.id
                    || repeats_artist(track, pick)
                    || track.genres.iter().any(|g| pick.genres.contains(g))
            })
        })
        .max_by_key(|track| preference(track))
        .map(|track| track.song.title.clone());
    Ok((because, picks.into_iter().map(|track| track.song.clone()).collect()))
}
