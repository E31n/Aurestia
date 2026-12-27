//! Share one selection between the playlist header and its pages. Library edits already bump
//! the revision. If a read arrives too soon, wake the screen again when it can get a fresh count.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::{PlaylistArtwork, SmartRules, TrackPage};
use au_contracts::error::CoreError;
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::{Playlist, PlaylistKind};
use au_library::smart::compile;
use au_store::library::LibraryRepo;
use au_store::playlists::PlaylistRepo;
use au_store::smart::Selection;
use tokio::sync::Mutex;

use crate::spine::EngineCx;

#[derive(Default)]
struct Cache {
    lists: BTreeMap<PlaylistId, Cached>,
    waking: bool,
}

struct Cached {
    rules: SmartRules,
    selection: Arc<Selection>,
    revision: u64,
    until: u64,
}

async fn selection(cx: &EngineCx, id: PlaylistId, rules: &SmartRules) -> Result<Arc<Selection>, CoreError> {
    let state = cx.state::<Mutex<Cache>>();
    let mut cache = state.lock().await;
    let revision = cx.slices.library.get().revision;
    let now = cx.rt.mono_ms();
    if let Some(entry) = cache.lists.get(&id)
        && entry.rules == *rules
        && now < entry.until
    {
        let result = entry.selection.clone();
        if entry.revision != revision && !cache.waking {
            let until = entry.until;
            cache.waking = true;
            wake_at(cx, until);
        }
        return Ok(result);
    }
    let result = Arc::new(
        compile(rules)?
            .playlist(id)
            .selection(cx.db()?, cx.rt.unix_ms())
            .await?,
    );
    cache.lists.insert(
        id,
        Cached {
            rules: rules.clone(),
            selection: result.clone(),
            revision,
            until: now.saturating_add(1_000),
        },
    );
    Ok(result)
}

fn wake_at(cx: &EngineCx, until: u64) {
    let own = cx.clone();
    cx.spawn(async move {
        own.rt.sleep_ms(until.saturating_sub(own.rt.mono_ms())).await;
        let state = own.state::<Mutex<Cache>>();
        let mut cache = state.lock().await;
        cache.waking = false;
        own.slices.library.update(|slice| {
            // This notification is not another edit. Keep other up-to-date entries current.
            for entry in cache.lists.values_mut() {
                if entry.revision == slice.revision {
                    entry.revision += 1;
                }
            }
            slice.revision += 1;
        });
    })
    .detach();
}

pub(super) async fn playlists(cx: &EngineCx) -> Result<Vec<Playlist>, CoreError> {
    let mut lists = PlaylistRepo::new(cx.db()?.clone()).list().await?;
    for list in &mut lists {
        if list.kind == PlaylistKind::Smart
            && let Some(rules) = &list.rules
        {
            let selected = selection(cx, list.id, rules).await?;
            list.track_count = u32::try_from(selected.ids.len()).unwrap_or(u32::MAX);
            list.duration_ms = selected.duration_ms;
            list.cover = list.cover.or(selected.cover);
        }
    }
    // A list of a source that is off, with nothing left in it to see.
    let sources = cx.slices.sources.get();
    let off = |id: SourceId| {
        sources
            .sources
            .iter()
            .any(|one| one.config.id == id && !one.config.enabled)
    };
    lists.retain(|list| list.track_count > 0 || !list.source.is_some_and(off));
    let state = cx.state::<Mutex<Cache>>();
    state
        .lock()
        .await
        .lists
        .retain(|id, _| lists.iter().any(|list| list.id == *id));
    Ok(lists)
}

pub(super) async fn artwork(cx: &EngineCx, ids: Vec<PlaylistId>) -> Result<Vec<PlaylistArtwork>, CoreError> {
    let rows = PlaylistRepo::new(cx.db()?.clone()).artwork(ids).await?;
    let mut result = Vec::with_capacity(rows.len());
    for (mut art, rules) in rows {
        if art.custom.is_none()
            && let Some(rules) = rules
        {
            let selected = selection(cx, art.id, &rules).await?;
            let first = page(cx, &selected.ids, 0, 4).await?;
            art.tracks = first.items.into_iter().map(|track| track.cover).collect();
        }
        result.push(art);
    }
    Ok(result)
}

pub(super) async fn items(
    cx: &EngineCx,
    id: PlaylistId,
    offset: u32,
    limit: u32,
) -> Result<Option<TrackPage>, CoreError> {
    let Some(rules) = PlaylistRepo::new(cx.db()?.clone()).smart_rules(id).await? else {
        return Ok(None);
    };
    let selected = selection(cx, id, &rules).await?;
    page(cx, &selected.ids, offset, limit).await.map(Some)
}

pub(super) async fn page(cx: &EngineCx, ids: &[TrackId], offset: u32, limit: u32) -> Result<TrackPage, CoreError> {
    let total = u32::try_from(ids.len()).unwrap_or(u32::MAX);
    let start = (offset as usize).min(ids.len());
    let end = start.saturating_add(limit.min(500) as usize).min(ids.len());
    let items = LibraryRepo::new(cx.db()?.clone())
        .tracks_by_ids(ids[start..end].to_vec())
        .await?;
    Ok(TrackPage { items, total, offset })
}
