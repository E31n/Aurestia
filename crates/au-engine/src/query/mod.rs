//! Answers to questions of the screens.

pub mod canvas;
pub(crate) mod covers;
mod recent;
mod smart;

use std::sync::OnceLock;

use au_contracts::engine::{Query, QueryResult, TrackPage, TrackSortKey};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::rt::TaskHandle;
use au_store::library::LibraryRepo;
use au_store::playlists::PlaylistRepo;
use au_store::search::SearchRepo;
use au_store::state::StateRepo;

use crate::spine::{EngineCx, unfilled};

/// The one search list of the app. Copies share it.
#[derive(Default)]
struct SearchState(OnceLock<SearchRepo>);

pub(crate) fn search_repo(cx: &EngineCx) -> Result<SearchRepo, CoreError> {
    let db = cx.db()?.clone();
    let state = cx.state::<SearchState>();
    Ok(state.0.get_or_init(|| SearchRepo::new(db)).clone())
}

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    None
}

/// Every query that no other module answers: `spine/table.rs`.
pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    let db = cx.db()?.clone();
    let library = LibraryRepo::new(db.clone());
    match query {
        Query::Tracks {
            filter,
            sort,
            offset,
            limit,
        } if sort.by == TrackSortKey::Random => {
            let ids = au_store::smart::random_ids(&db, &filter, sort.descending, cx.rt.unix_ms()).await?;
            Ok(QueryResult::Tracks(smart::page(cx, &ids, offset, limit).await?))
        }
        Query::Tracks {
            filter,
            sort,
            offset,
            limit,
        } => Ok(QueryResult::Tracks(
            library.tracks(filter, sort, offset, limit.min(500)).await?,
        )),
        Query::Albums {
            filter,
            sort,
            offset,
            limit,
        } => Ok(QueryResult::Albums(
            library.albums(filter, sort, offset, limit.min(500)).await?,
        )),
        Query::Artists { offset, limit } => Ok(QueryResult::Artists(library.artists(offset, limit.min(500)).await?)),
        Query::Album { id } => Ok(QueryResult::Album(library.album(id).await?)),
        Query::Artist { id } => Ok(QueryResult::Artist(library.artist(id).await?)),
        Query::Playlists => Ok(QueryResult::Playlists(smart::playlists(cx).await?)),
        Query::PlaylistArtwork { ids } => Ok(QueryResult::PlaylistArtwork(smart::artwork(cx, ids).await?)),
        Query::PlaylistSources => Ok(QueryResult::PlaylistSources(
            PlaylistRepo::new(db.clone()).sources().await?,
        )),
        Query::PlaylistItems { id, offset, limit } => {
            if let Some(page) = smart::items(cx, id, offset, limit).await? {
                return Ok(QueryResult::Tracks(page));
            }
            let page = PlaylistRepo::new(db.clone()).items(id, offset, limit.min(500)).await?;
            let total = page.total;
            let ids: Vec<TrackId> = page.items.into_iter().map(|item| item.track).collect();
            let items = library.tracks_by_ids(ids).await?;
            Ok(QueryResult::Tracks(TrackPage { items, total, offset }))
        }
        Query::Folder {
            source,
            path,
            offset,
            limit,
        } => Ok(QueryResult::Folder(
            library.folder(source, path, offset, limit.min(500)).await?,
        )),
        Query::Search { text, limit } => {
            let hits = search_repo(cx)?.search(&text, limit.min(500)).await?;
            Ok(QueryResult::Search(hits))
        }
        Query::Recent { what, limit } => {
            let items = recent::recent(cx, &db, what, limit.min(500)).await?;
            Ok(QueryResult::Recent(items))
        }
        Query::Bookmarks { track } => Ok(QueryResult::Bookmarks(
            StateRepo::new(db.clone()).bookmarks(track).await?,
        )),
        Query::Stats { range } => {
            let platform = cx.platform.clone();
            let now = cx.rt.unix_ms();
            let report = StateRepo::new(db.clone())
                .stats(range, now, move |at| platform.utc_offset_min(at))
                .await?;
            Ok(QueryResult::Stats(report))
        }
        Query::Cover { id, px } => {
            let cache = covers::covers(cx)?;
            Ok(QueryResult::Cover(cache.get(id, px).await?))
        }
        Query::SourceLikes { source, mut items } => {
            items.truncate(500);
            Ok(QueryResult::SourceLikes(library.source_likes(source, items).await?))
        }
        Query::TracksByIds { ids } => {
            let items = library.tracks_by_ids(ids).await?;
            let total = u32::try_from(items.len()).unwrap_or(u32::MAX);
            Ok(QueryResult::Tracks(TrackPage {
                items,
                total,
                offset: 0,
            }))
        }
        _ => unfilled(),
    }
}
