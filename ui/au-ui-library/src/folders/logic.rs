//! Loading a folder, moving through its history and playing from it.

use au_contracts::engine::{Intent, PlayTarget, Query, QueryResult, QueueIntent, Start};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_ui_kit::t;
use gpui_kit::{Context, ScrollStrategy, UniformListScrollHandle};

use super::{FOLDER_PAGE, FolderView};
use crate::tracks::ui::artists_line;

impl FolderView {
    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.error = None;
        self.folders.clear();
        self.tracks.clear();
        self.track_total = None;
        self.selected_track = None;
        self.folder_scroll = UniformListScrollHandle::new();
        self.tracks_scroll = UniformListScrollHandle::new();
        self.request_page(0, cx);
        cx.notify();
    }

    pub(super) fn track(&self, index: usize) -> Option<&au_contracts::model::Track> {
        let size = FOLDER_PAGE as usize;
        self.tracks.get(&(index / size))?.get(index % size)
    }

    /// Keep the measurement row and the pages next to the viewport. One
    /// outstanding read is enough: its notification draws the latest viewport.
    pub(super) fn request_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if self.loading || self.error.is_some() || self.tracks.contains_key(&page) {
            return;
        }
        let Some(source) = self.source else {
            return;
        };
        self.loading = true;
        let generation = self.generation;
        let offset = page as u32 * FOLDER_PAGE;
        let path = self.path.clone();
        let engine = self.ui.engine.clone();
        cx.spawn(async move |view, cx| {
            let answer = engine
                .query(Query::Folder {
                    source,
                    path,
                    offset,
                    limit: FOLDER_PAGE,
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.loading = false;
                match answer {
                    Ok(QueryResult::Folder(result))
                        if result.tracks.offset == offset
                            && result.tracks.items.len()
                                == result.tracks.total.saturating_sub(offset).min(FOLDER_PAGE) as usize =>
                    {
                        if offset == 0 {
                            view.folders = result.folders;
                        }
                        view.track_total = Some(result.tracks.total);
                        view.tracks.retain(|&index, _| index == 0 || index.abs_diff(page) <= 1);
                        view.tracks.insert(page, result.tracks.items);
                    }
                    Ok(_) => view.error = Some(CoreError::new(ErrorCode::Internal, "expected a complete folder page")),
                    Err(error) => view.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn navigate(&mut self, path: String, cx: &mut Context<Self>) {
        let path = path.trim_matches('/').to_owned();
        if path == self.path {
            return;
        }
        self.history.truncate(self.at + 1);
        self.history.push(path.clone());
        self.at = self.history.len() - 1;
        self.path = path;
        self.load(cx);
    }

    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.at == 0 {
            return;
        }
        self.at -= 1;
        self.path = self.history[self.at].clone();
        self.load(cx);
    }

    pub(super) fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.at + 1 >= self.history.len() {
            return;
        }
        self.at += 1;
        self.path = self.history[self.at].clone();
        self.load(cx);
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
    }

    pub(super) fn play_current(&self) {
        let Some(source) = self.source else {
            return;
        };
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source,
                path: self.path.clone(),
            },
            start: Start::First,
            shuffle: None,
        }));
    }

    pub(super) fn play_track(&self, id: TrackId) {
        let Some(source) = self.source else {
            return;
        };
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source,
                path: self.path.clone(),
            },
            start: Start::Song { id },
            shuffle: None,
        }));
    }

    pub(super) fn click_track(&mut self, index: usize, double: bool, cx: &mut Context<Self>) {
        self.selected_track = Some(index);
        if double && let Some(track) = self.track(index) {
            self.play_track(track.id);
        }
        cx.notify();
    }

    pub(super) fn move_track_selection(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        let Some(last) = self.track_total.unwrap_or_default().checked_sub(1) else {
            return false;
        };
        let last = last as usize;
        let next = match (self.selected_track, forward) {
            (Some(index), true) => (index + 1).min(last),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        };
        self.selected_track = Some(next);
        self.tracks_scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    pub(super) fn activate_track_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self
            .selected_track
            .and_then(|index| self.track(index))
            .map(|track| track.id)
        else {
            return false;
        };
        self.play_track(id);
        cx.notify();
        true
    }

    pub(super) fn folder_row_label(name: &str, tracks: u32) -> String {
        let songs = t!("find.folder-songs", count = tracks);
        format!("{name} — {songs}")
    }

    pub(super) fn track_row_label(title: &str, artists: &[au_contracts::model::ArtistRef]) -> String {
        let artists = artists_line(artists);
        if artists.is_empty() {
            title.to_owned()
        } else {
            format!("{title} — {artists}")
        }
    }
}
