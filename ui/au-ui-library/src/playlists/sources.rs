//! Source summaries come from the whole playlist, including pages we haven't opened.

use std::collections::BTreeMap;

use au_contracts::engine::{EngineApi, Query, QueryResult, SourcesSlice};
use au_contracts::ids::{PlaylistId, SourceId};
use au_contracts::model::{Playlist, SyncState, Track};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_ui_kit::controls::IconName;
use au_ui_kit::{UiCx, t};
use gpui_kit::SharedString;

pub(super) type PlaylistSources = BTreeMap<PlaylistId, Vec<SourceId>>;

pub(super) async fn load(engine: &dyn EngineApi) -> PlaylistSources {
    match engine.query(Query::PlaylistSources).await {
        Ok(QueryResult::PlaylistSources(sources)) => sources.into_iter().collect(),
        _ => PlaylistSources::new(),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Sync {
    Unsynced,
    Synced,
    ServerOnly,
    Pending,
    Conflict,
    Unknown,
}

impl Sync {
    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Unsynced => t!("playlists.sync-local"),
            Self::Synced => t!("playlists.sync-synced"),
            Self::ServerOnly => t!("playlists.sync-server"),
            Self::Pending => t!("playlists.sync-waiting"),
            Self::Conflict => t!("playlists.sync-conflict"),
            Self::Unknown => t!("playlists.sync-unknown"),
        }
    }
}

pub(super) struct Summary {
    pub label: SharedString,
    pub icon: IconName,
    pub sync: Sync,
    pub share: bool,
}

fn config(sources: &SourcesSlice, id: SourceId) -> Option<&SourceConfig> {
    sources.sources.iter().find(|s| s.config.id == id).map(|s| &s.config)
}

pub(super) fn summary(ui: &UiCx, playlist: &Playlist, ids: Option<&[SourceId]>) -> Summary {
    let sources = ui.engine.slices().sources.borrow();
    let ids = ids.unwrap_or_default();
    let mut unknown = ids.is_empty() && playlist.track_count != 0;
    let mut local = false;
    let mut server = None;
    let mut many = false;
    // An empty playlist still has a destination. A server-bound list with only
    // local additions still needs to explain where those songs will stay.
    for id in playlist.source.into_iter().chain(ids.iter().copied()) {
        match config(&sources, id) {
            None => unknown = true,
            Some(s) if s.kind == SourceKind::Local => local = true,
            Some(s) => {
                many |= server.is_some_and(|other: &SourceConfig| other.id != id);
                server = Some(s);
            }
        }
    }
    let (label, icon) = match (many, local, server) {
        (true, true, _) => (t!("playlists.source-many-local"), IconName::Layers),
        (true, false, _) => (t!("playlists.source-many"), IconName::Layers),
        _ if unknown => (t!("playlists.source-unknown"), IconName::InfoCircle),
        (_, true, Some(s)) => (
            t!("playlists.source-plus-local", name = s.name.clone()),
            IconName::Server,
        ),
        (_, false, Some(s)) => (SharedString::from(s.name.clone()), IconName::Server),
        _ => (t!("playlists.source-local"), IconName::Monitor),
    };
    let sync = match playlist.sync {
        SyncState::Conflict => Sync::Conflict,
        SyncState::Pending => Sync::Pending,
        SyncState::LocalOnly => Sync::Unsynced,
        _ if many || playlist.source.is_none() => Sync::Unsynced,
        _ if unknown => Sync::Unknown,
        _ if server.is_none() => Sync::Unsynced,
        SyncState::Synced if local => Sync::ServerOnly,
        SyncState::Synced => Sync::Synced,
        _ => Sync::Unknown,
    };
    let share = !unknown && !local && !many && playlist.track_count > 0 && playlist.source.is_some();
    Summary {
        label,
        icon,
        sync,
        share,
    }
}

/// Mirror the effective version used by PlaylistSources, independent of the view sort.
pub(super) fn song_source(ui: &UiCx, preferred: Option<SourceId>, track: &Track) -> SharedString {
    let sources = ui.engine.slices().sources.borrow();
    let versions = &track.versions;
    let version = versions
        .iter()
        .find(|v| Some(v.source) == preferred)
        .or_else(|| {
            versions
                .iter()
                .find(|v| config(&sources, v.source).is_some_and(|s| s.kind == SourceKind::Local))
        })
        .or_else(|| versions.first());
    version
        .and_then(|v| config(&sources, v.source))
        .map(|s| SharedString::from(s.name.clone()))
        .unwrap_or_else(|| t!("playlists.source-unknown"))
}
