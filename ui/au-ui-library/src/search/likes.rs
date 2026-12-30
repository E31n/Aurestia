//! Search answers are snapshots. A like must follow the song, even when it occurs
//! in multiple sections, without changing the metadata we send back to a provider.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use au_contracts::engine::{Intent, LibraryIntent, PlayTarget, Query, QueryResult};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::model::Track;
use gpui_kit::{Context, Task};

use super::SearchView;
use super::model::{ItemKey, ItemKind, SearchItem, find_item};

#[derive(Default)]
pub(super) struct Likes {
    local: BTreeMap<TrackId, bool>,
    remote: BTreeMap<SourceId, BTreeMap<String, bool>>,
    refresh: Option<Task<()>>,
}

fn known(item: &SearchItem) -> Option<&Track> {
    match &item.kind {
        ItemKind::Track(track) => Some(track),
        ItemKind::Lyric(hit) => Some(&hit.track),
        ItemKind::Live { hit, .. } => hit.known.as_ref(),
        _ => None,
    }
}

impl Likes {
    pub(super) fn liked(&self, item: &SearchItem) -> Option<bool> {
        if let Some(track) = known(item) {
            return Some(self.local.get(&track.id).copied().unwrap_or(track.state.liked));
        }
        let ItemKind::Live { source, hit } = &item.kind else {
            return None;
        };
        Some(
            self.remote
                .get(source)
                .and_then(|items| items.get(&hit.track.item))
                .copied()
                .or(hit.track.liked)
                .unwrap_or(false),
        )
    }

    pub(super) fn retain_sources(&mut self, active: &[SourceId]) {
        self.remote.retain(|id, _| active.contains(id));
    }
}

impl SearchView {
    pub(super) fn toggle_like(&mut self, key: &ItemKey, cx: &mut Context<Self>) {
        let Some(item) = find_item(&self.rows, key) else { return };
        let Some(liked) = self.likes.liked(item) else { return };
        let on = !liked;
        let what = if let Some(track) = known(item) {
            self.likes.local.insert(track.id, on);
            PlayTarget::Tracks(vec![track.id])
        } else if let ItemKind::Live { source, hit } = &item.kind {
            self.likes
                .remote
                .entry(*source)
                .or_default()
                .insert(hit.track.item.clone(), on);
            PlayTarget::Remote {
                source: *source,
                items: vec![hit.track.clone()],
            }
        } else {
            return;
        };
        self.ui
            .engine
            .dispatch(Intent::Library(LibraryIntent::SetLiked { what, on }));
        cx.notify();
        // A failed write might not bump the revision. Reconcile known tracks in that case too.
        self.refresh_likes(cx);
    }

    pub(super) fn refresh_likes(&mut self, cx: &mut Context<Self>) {
        let mut ids = BTreeSet::new();
        if let Some(answer) = &self.library.hits {
            ids.extend(answer.hits.tracks.iter().map(|t| t.id));
            ids.extend(answer.hits.lyrics.iter().map(|h| h.track.id));
        }
        for section in &self.live {
            if let Some(answer) = &section.hits {
                ids.extend(answer.hits.iter().filter_map(|h| h.known.as_ref().map(|t| t.id)));
            }
        }
        if ids.is_empty() {
            return;
        }
        // Collapse revision bursts while a library scan is active. Replacing the task on
        // another click or query prevents an older response undoing the user's action.
        let engine = self.ui.engine.clone();
        self.likes.refresh = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let Ok(QueryResult::Tracks(page)) = engine
                .query(Query::TracksByIds {
                    ids: ids.into_iter().collect(),
                })
                .await
            else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                view.likes
                    .local
                    .extend(page.items.into_iter().map(|track| (track.id, track.state.liked)));
                cx.notify();
            });
        }));
    }
}
