//! Interleave evidence from the server, credits, genres and listening sessions. Sparse tags still leave a daily
//! sample. Keep the same limits when joining a new batch to an existing queue.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use au_contracts::error::CoreError;
use au_contracts::ids::{ArtistId, SourceId, TrackId};
use au_contracts::provider::{Capabilities, MediaProvider};
use au_store::state::StateRepo;
use au_store::state::mixes::{Candidate, MixSong, Pool};
use fastrand::Rng;

use super::Session;

const BATCH: usize = 25;
const REMEMBER: usize = 100;
const SERVER_MS: u64 = 30;

async fn similar(repo: &StateRepo, session: &Session<'_>) -> Option<(SourceId, Vec<String>)> {
    let cx = session.cx;
    let capable = |provider: &Arc<dyn MediaProvider>| provider.capabilities().contains(Capabilities::SIMILAR);
    if !cx.providers.enabled().iter().any(capable) {
        return None;
    }
    let versions = repo.radio_sources(session.seed).await.ok()?;
    let (provider, item) = versions
        .into_iter()
        .find_map(|(source, item)| cx.providers.get(source).filter(capable).map(|p| (p, item)))?;
    let mut items = tokio::select! {
        biased;
        result = provider.similar(&item, 50) => result.ok()?,
        () = cx.rt.sleep_ms(SERVER_MS) => return None,
    };
    items.truncate(50);
    items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.item.cmp(&b.item)));
    Some((provider.source(), items.into_iter().map(|item| item.item).collect()))
}

pub(super) async fn select(
    session: &Session<'_>,
    played: &[TrackId],
    today: i64,
) -> Result<(String, Vec<MixSong>), CoreError> {
    let repo = StateRepo::new(session.cx.db.clone());
    let played = &played[played.len().saturating_sub(REMEMBER)..];
    let mut history = played.to_vec();
    history.extend(session.skipped);
    let mut rng = Rng::with_seed(today as u64 ^ (session.seed.0 as u64).rotate_left(32));
    let pivot = rng.i64(0..i64::MAX);
    // A cached answer can supply candidates immediately. Otherwise race the provider against the local read:
    // once the library is ready there is no reason to wait out even a short network timeout.
    let choices = tokio::select! {
        biased;
        Some(server) = similar(&repo, session) => {
            repo.radio_candidates(session.seed, Some(server), &history, pivot).await?
        }
        local = repo.radio_candidates(session.seed, None, &history, pivot) => local?,
    };
    let Some(seed) = choices.iter().find(|c| c.pool == Pool::Seed) else {
        return Ok((String::new(), Vec::new()));
    };

    let credits: BTreeMap<_, _> = choices.iter().map(|c| (c.song.id, c.artists.as_slice())).collect();
    let artists = |id: &TrackId| credits.get(id).copied().unwrap_or_default();
    let avoid = session.skipped.as_ref().map(artists).unwrap_or_default();
    let mut recent: VecDeque<_> = played.iter().rev().take(19).map(artists).collect();
    let mut pools: BTreeMap<Pool, Vec<&Candidate>> = BTreeMap::new();
    for candidate in &choices {
        if matches!(candidate.pool, Pool::Seed | Pool::History)
            || played.contains(&candidate.song.id)
            || Some(candidate.song.id) == session.skipped
            || candidate.artists.iter().any(|artist| avoid.contains(artist))
        {
            continue;
        }
        pools.entry(candidate.pool).or_default().push(candidate);
    }
    for (&pool, songs) in &mut pools {
        if pool != Pool::Server {
            rng.shuffle(songs);
        }
    }

    let mut result = Vec::new();
    while result.len() < BATCH {
        let before = result.len();
        for songs in pools.values_mut() {
            if let Some(index) = songs.iter().position(|c| fits(&recent, &c.artists)) {
                let next = songs.remove(index);
                recent.push_front(next.artists.as_slice());
                recent.truncate(19);
                result.push(next.song.clone());
                if result.len() == BATCH {
                    break;
                }
            }
        }
        if result.len() == before {
            break;
        }
    }
    Ok((seed.song.title.clone(), result))
}

fn fits(recent: &VecDeque<&[ArtistId]>, artists: &[ArtistId]) -> bool {
    artists.iter().all(|artist| {
        recent
            .iter()
            .filter(|credits| credits.contains(artist))
            .nth(1)
            .is_none()
    })
}
