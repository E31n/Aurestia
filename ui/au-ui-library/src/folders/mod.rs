//! Folders: everything below one folder of one source, as it is on the disk.

mod logic;
mod render;
mod rows;

use std::collections::BTreeMap;

use au_contracts::engine::FolderEntry;
use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::model::Track;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::Capabilities;
use au_ui_kit::{Registry, UiCx, follow};
use gpui_kit::{App, AppContext as _, Entity, FocusHandle, UniformListScrollHandle, Window};

/// How many songs one page of a folder asks for. `Query::Folder` allows at most 500.
pub const FOLDER_PAGE: u32 = 500;
pub(super) const ROW_HEIGHT: f32 = 44.0;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Folders, |route, ui, window, cx| {
        FolderView::new(route, ui, window, cx).into()
    });
}

pub(super) struct FolderView {
    pub(super) ui: UiCx,
    pub(super) source: Option<SourceId>,
    pub(super) path: String,
    pub(super) history: Vec<String>,
    pub(super) at: usize,
    pub(super) revision: u64,
    pub(super) generation: u64,
    pub(super) loading: bool,
    pub(super) error: Option<CoreError>,
    pub(super) folders: Vec<FolderEntry>,
    pub(super) tracks: BTreeMap<usize, Vec<Track>>,
    pub(super) track_total: Option<u32>,
    pub(super) selected_track: Option<usize>,
    pub(super) tracks_focus: FocusHandle,
    pub(super) folder_scroll: UniformListScrollHandle,
    pub(super) tracks_scroll: UniformListScrollHandle,
}

impl FolderView {
    fn new(route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> Entity<Self> {
        let path = route.text.unwrap_or_default().trim_matches('/').to_owned();
        let requested = route.id.map(SourceId);
        let source = requested.or_else(|| {
            let sources = ui.engine.slices().sources.borrow().clone();
            pick_source(sources.as_ref())
        });
        let revision = ui.engine.slices().library.borrow().revision;
        cx.new(|cx| {
            let tracks_focus = cx.focus_handle().tab_stop(true);
            let mut view = Self {
                ui,
                source,
                path: path.clone(),
                history: vec![path],
                at: 0,
                revision,
                generation: 0,
                loading: false,
                error: None,
                folders: Vec::new(),
                tracks: BTreeMap::new(),
                track_total: None,
                selected_track: None,
                tracks_focus,
                folder_scroll: UniformListScrollHandle::new(),
                tracks_scroll: UniformListScrollHandle::new(),
            };
            follow(
                &view.ui.engine.slices().sources,
                cx,
                |view: &mut FolderView, slice, cx| {
                    let keep = view.source.is_some_and(|source| {
                        slice
                            .sources
                            .iter()
                            .any(|status| status.config.id == source && status.config.enabled)
                    });
                    if !keep {
                        let source = pick_source(slice.as_ref());
                        if view.source != source {
                            view.source = source;
                            view.path.clear();
                            view.history = vec![String::new()];
                            view.at = 0;
                            view.load(cx);
                        }
                    }
                },
            );
            follow(
                &view.ui.engine.slices().library,
                cx,
                |view: &mut FolderView, slice, cx| {
                    if slice.revision > view.revision {
                        view.revision = slice.revision;
                        if view.source.is_some() {
                            view.refresh(cx);
                        }
                    }
                },
            );
            if view.source.is_some() {
                view.load(cx);
            }
            view
        })
    }
}

/// The first enabled source that can be indexed; else any enabled one.
fn pick_source(sources: &au_contracts::engine::SourcesSlice) -> Option<SourceId> {
    sources
        .sources
        .iter()
        .find(|status| status.config.enabled && status.capabilities.contains(Capabilities::INDEXABLE))
        .or_else(|| sources.sources.iter().find(|status| status.config.enabled))
        .map(|status| status.config.id)
}
