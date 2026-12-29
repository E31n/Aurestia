//! A finite, on-device mix. The same local day and library state produce the same card and play order.

use std::collections::BTreeMap;

use au_contracts::error::CoreError;
use au_store::state::StateRepo;
use au_store::state::mixes::{MixSong, RecommendationCandidate as Candidate};
use fastrand::Rng;

use super::Context;

const DAY: i64 = 86_400_000;
const LENGTH: usize = 24;

// Cap repeat plays so one well-worn track can't outweigh a whole library of likes.
fn preference(track: &Candidate) -> i32 {
    let rating = i32::from(track.rating.unwrap_or(3)) - 3;
    8 * i32::from(track.liked) + 3 * rating + 4 * track.plays.min(3) as i32 - 4 * track.skips.min(4) as i32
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
            let avoid = track.skips > track.plays || track.rating.is_some_and(|stars| stars <= 2);
            let affinity =
                2 * strongest(&track.artists, &artists).clamp(-4, 10) + strongest(&track.genres, &genres).clamp(-2, 8);
            let fresh = if track.plays == 0 { 4 } else { 0 };
            let score = preference(track) + affinity + fresh;
            (track, avoid, recent, score)
        })
        .collect();
    // Break equal scores fairly across the library, including a completely cold start.
    rng.shuffle(&mut ranked);

    // Leave room for tomorrow's picks. Soft spacing also works with a single artist or album.
    let length = LENGTH.min(ranked.len().div_ceil(2));
    let mut picks: Vec<&Candidate> = Vec::with_capacity(length);
    while picks.len() < length {
        // Give unheard music a regular spot even when there are enough favourites to fill the mix.
        let explore = picks.len() % 4 == 3;
        let best = ranked
            .iter()
            .enumerate()
            .max_by_key(|(_, (track, avoid, recent, score))| {
                let mut window = picks.iter().rev().take(3);
                let artist = window.clone().any(|other| repeats_artist(track, other));
                let album = track.album.is_some() && window.any(|other| other.album == track.album);
                let spaced = score - 32 * i32::from(artist) - 12 * i32::from(album);
                (!avoid, !recent, explore && track.plays == 0 && !track.liked, spaced)
            });
        let Some((index, _)) = best else {
            break;
        };
        picks.push(ranked.swap_remove(index).0);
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
