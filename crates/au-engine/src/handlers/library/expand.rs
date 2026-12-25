//! Turning a `PlayTarget` into the songs it names, storing live results on the way.

use au_contracts::engine::{ItemOrigin, PlayTarget, QueueEntry, TrackFilter, TrackSortKey};
use au_contracts::error::CoreError;
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::library::KeyedTrack;
use au_contracts::model::Track;
use au_contracts::provider::RemoteTrack;
use au_library::matching::key_track;
use au_library::smart::compile;
use au_store::library::LibraryRepo;
use au_store::playlists::PlaylistRepo;
use au_store::smart::random_ids;

use crate::query;
use crate::spine::EngineCx;

pub(super) async fn expand(cx: &EngineCx, what: &PlayTarget) -> Result<Vec<QueueEntry>, CoreError> {
    let library = LibraryRepo::new(cx.db()?.clone());
    let target = match what {
        PlayTarget::Album(id) => {
            // Use exactly the same version selection and disc order as the album page.
            let detail = library.album(*id).await?;
            return Ok(detail.discs.iter().flatten().map(entry).collect());
        }
        PlayTarget::Mix(kind) => PlayTarget::Tracks(cx.mix(*kind).await?),
        PlayTarget::Playlist(id) => {
            let db = cx.db()?;
            match PlaylistRepo::new(db.clone()).smart_rules(*id).await? {
                Some(rules) => {
                    let ids = compile(&rules)?
                        .playlist(*id)
                        .ids(db, cx.rt.unix_ms(), rules.sort)
                        .await?;
                    PlayTarget::Tracks(ids)
                }
                None => what.clone(),
            }
        }
        PlayTarget::List {
            filter: TrackFilter::Rules(rules),
            sort,
        } => PlayTarget::Tracks(cx.matching(rules, *sort).await?),
        PlayTarget::List { filter, sort } if sort.by == TrackSortKey::Random => {
            PlayTarget::Tracks(random_ids(cx.db()?, filter, sort.descending, cx.rt.unix_ms()).await?)
        }
        PlayTarget::Remote { source, items } => PlayTarget::Tracks(remote_entries(cx, &library, *source, items).await?),
        other => other.clone(),
    };
    library.queue_entries(target).await
}

pub(super) fn entry(track: &Track) -> QueueEntry {
    QueueEntry {
        track: track.id,
        album: track.album.as_ref().map(|album| album.id),
        artist: track.artists.first().map(|artist| artist.id),
        duration_ms: track.duration_ms,
        origin: ItemOrigin::Context,
        rating: track.state.rating,
        last_played_at: track.state.last_played_at,
    }
}

async fn remote_entries(
    cx: &EngineCx,
    library: &LibraryRepo,
    source: SourceId,
    items: &[RemoteTrack],
) -> Result<Vec<TrackId>, CoreError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let readings = cx.hooks.reading.as_deref();
    let now = cx.rt.unix_ms();
    let keyed: Vec<KeyedTrack> = items
        .iter()
        .map(|item| {
            let mut keyed = key_track(source, item, readings);
            keyed.remote.added_at.get_or_insert(now);
            keyed
        })
        .collect();
    let stats = library.upsert(source, keyed).await?;
    let ids = library
        .item_tracks(source, items.iter().map(|item| item.item.clone()).collect())
        .await?;
    if stats.new_tracks > 0 || stats.new_versions > 0 || stats.updated > 0 {
        if let Ok(search) = query::search_repo(cx)
            && let Err(error) = search.reindex(ids.clone()).await
        {
            tracing::warn!(%error, "the search list could not keep up with stored live results");
        }
        super::listen::refresh_counts(cx, true).await;
    }
    Ok(ids)
}
