//! Everyday mixes. The cards and their play targets use the same selection and the same local day.

mod for_you;
mod radio;

use std::collections::BTreeSet;

use au_contracts::engine::{MixCard, MixKind};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::platform::Platform;
use au_contracts::provider::Providers;
use au_contracts::rt::Runtime;
use au_store::db::Db;
use au_store::state::StateRepo;
use au_store::state::mixes::MixSong;
use fastrand::Rng;

pub struct Context<'a> {
    pub db: &'a Db,
    pub rt: &'a dyn Runtime,
    pub platform: &'a dyn Platform,
    pub providers: &'a dyn Providers,
}

impl Context<'_> {
    fn today(&self) -> i64 {
        let now = self.rt.unix_ms();
        (now + i64::from(self.platform.utc_offset_min(now)) * 60_000).div_euclid(86_400_000)
    }
}

pub struct Session<'a> {
    pub cx: &'a Context<'a>,
    pub seed: TrackId,
    /// A song left before twenty seconds. Avoid its credits in the next batch.
    pub skipped: Option<TrackId>,
}

/// A song the listener returns to is a good starting point. With no history yet, use a recent addition.
pub async fn list(cx: &Context<'_>) -> Result<Vec<MixCard>, CoreError> {
    let today = cx.today();
    let mut cards = Vec::new();
    let mut sets = Vec::new();
    // Include the personal mix in the same overlap checks as other cards.
    // Continue to derive the radio seed from the existing daily lists.
    let (because, songs) = for_you::select(cx, today).await?;
    add_card(
        &mut cards,
        &mut sets,
        MixKind::ForYou,
        because.as_deref().unwrap_or_default(),
        &songs,
    );
    let mut seed = None;
    for kind in [
        MixKind::MostPlayed,
        MixKind::OnThisDay,
        MixKind::ForgottenFavorites,
        MixKind::RecentlyAdded,
    ] {
        let songs = daily(cx, kind, today).await?;
        if seed.is_none() && !songs.is_empty() {
            let index = Rng::with_seed(today as u64).usize(..songs.len().min(10));
            seed = Some(songs[index].id);
        }
        if let Some(first) = songs.first() {
            add_card(&mut cards, &mut sets, kind, &first.title, &songs);
        }
    }
    if let Some(seed) = seed {
        let session = Session {
            cx,
            seed,
            skipped: None,
        };
        let (title, songs) = radio::select(&session, &[], today).await?;
        add_card(&mut cards, &mut sets, MixKind::SongRadio { seed }, &title, &songs);
    }
    Ok(cards)
}

fn add_card(
    cards: &mut Vec<MixCard>,
    sets: &mut Vec<BTreeSet<TrackId>>,
    kind: MixKind,
    because: &str,
    songs: &[MixSong],
) {
    let ids: BTreeSet<_> = songs.iter().map(|song| song.id).collect();
    // Compare with the union so that a small, focused selection can still live beside a long one.
    if ids.is_empty()
        || sets.iter().any(|other| {
            let common = other.intersection(&ids).count();
            common * 5 >= 4 * (ids.len() + other.len() - common)
        })
    {
        return;
    }
    let mut seen = BTreeSet::new();
    let covers = songs
        .iter()
        .filter_map(|song| song.cover)
        .filter(|cover| seen.insert(*cover))
        .take(4)
        .collect();
    cards.push(MixCard {
        kind,
        because: (!because.is_empty()).then(|| because.to_owned()),
        covers,
        count: ids.len() as u32,
    });
    sets.push(ids);
}

async fn daily(cx: &Context<'_>, kind: MixKind, today: i64) -> Result<Vec<MixSong>, CoreError> {
    let mut songs = StateRepo::new(cx.db.clone())
        .daily_songs(kind, today, |at| cx.platform.utc_offset_min(at))
        .await?;
    if kind == MixKind::ForgottenFavorites {
        Rng::with_seed(today as u64).shuffle(&mut songs);
        songs.truncate(50);
    }
    Ok(songs)
}

pub async fn build(kind: MixKind, cx: &Context<'_>) -> Result<Vec<TrackId>, CoreError> {
    match kind {
        MixKind::ForYou => Ok(for_you::select(cx, cx.today())
            .await?
            .1
            .into_iter()
            .map(|s| s.id)
            .collect()),
        MixKind::SongRadio { seed } | MixKind::VibeRadio { seed } => {
            extend(
                &Session {
                    cx,
                    seed,
                    skipped: None,
                },
                &[],
            )
            .await
        }
        _ => Ok(daily(cx, kind, cx.today())
            .await?
            .into_iter()
            .map(|song| song.id)
            .collect()),
    }
}

/// The queue is in play order, including songs waiting to play. Its last hundred protect the join between batches.
pub async fn extend(session: &Session<'_>, played: &[TrackId]) -> Result<Vec<TrackId>, CoreError> {
    let (_, songs) = radio::select(session, played, session.cx.today()).await?;
    Ok(songs.into_iter().map(|song| song.id).collect())
}
