//! What the search page does with answers, keys and clicks.

use au_contracts::engine::{
    Intent, LibraryIntent, LyricHit, PlayTarget, PlaybackIntent, PlaybackSlice, Query, QueryResult, QueueIntent,
    SourcesSlice, Start,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceKind};
use au_ui_kit::UiCx;
use gpui_kit::{App, Context, ScrollStrategy};

use super::filter::Filter;
use super::model::{Hits, ItemKey, ItemKind, LibraryState, LiveHits, LiveSection, PendingSeek, find_item};

impl super::SearchView {
    pub(super) fn text_changed(&mut self, text: String, cx: &mut Context<Self>) {
        if self.text == text {
            return;
        }
        self.text = text;
        self.preview = None;
        self.queries.clear();
        self.debounce = None;
        self.debouncing = false;
        self.generation = self.generation.wrapping_add(1);
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        if self.text.trim().is_empty() {
            self.requested.clear();
            self.filter = Filter::All;
            self.library = LibraryState::default();
            for section in &mut self.live {
                section.hits = None;
                section.error = None;
                section.loading = false;
            }
            self.selected = None;
            self.rebuild_rows();
            cx.notify();
            return;
        }
        self.schedule_query(cx);
        // Keep the previous rows dimmed while typing. Rebuilding a filtered
        // list here would clone the same results on every keystroke.
        if self.selectable.is_empty() {
            self.rebuild_rows();
        }
        cx.notify();
    }

    pub(super) fn schedule_query(&mut self, cx: &mut Context<Self>) {
        self.debounce = None;
        if self.text.trim().is_empty() {
            self.debouncing = false;
            return;
        }
        self.debouncing = true;
        self.debounce = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(super::DEBOUNCE).await;
            let _ = view.update(cx, |view, cx| {
                view.debouncing = false;
                view.start_query(cx);
            });
        }));
    }

    fn start_query(&mut self, cx: &mut Context<Self>) {
        self.debouncing = false;
        let text = self.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.requested = text.clone();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.library.loading = true;
        self.library.error = None;
        for section in &mut self.live {
            section.loading = true;
            section.error = None;
        }

        let ui = self.ui.clone();
        let query_text = text.clone();
        self.queries.push(cx.spawn(async move |view, cx| {
            let answer = ui
                .engine
                .query(Query::Search {
                    text: query_text.clone(),
                    limit: super::SEARCH_LIMIT,
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.library.loading = false;
                match answer {
                    Ok(QueryResult::Search(hits)) => {
                        view.library.error = None;
                        view.library.hits = Some(Hits { text: query_text, hits });
                    }
                    Ok(_) => {
                        view.library.error = Some(CoreError::new(ErrorCode::Internal, "expected search results"));
                        view.library.hits = None;
                    }
                    Err(error) => {
                        view.library.error = Some(error);
                        view.library.hits = None;
                    }
                }
                view.rebuild_rows();
                cx.notify();
            });
        }));

        let sources: Vec<SourceId> = self.live.iter().map(|section| section.source).collect();
        for source in sources {
            self.spawn_live(source, generation, &text, cx);
        }
        self.rebuild_rows();
        cx.notify();
    }

    fn spawn_live(&mut self, source: SourceId, generation: u64, text: &str, cx: &mut Context<Self>) {
        let ui = self.ui.clone();
        let query_text = text.to_owned();
        self.queries.push(cx.spawn(async move |view, cx| {
            let answer = ui
                .engine
                .query(Query::SearchSource {
                    source,
                    text: query_text.clone(),
                    limit: super::SEARCH_LIMIT,
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.generation != generation {
                    return;
                }
                {
                    let Some(section) = view.live.iter_mut().find(|section| section.source == source) else {
                        return;
                    };
                    section.loading = false;
                    match answer {
                        Ok(QueryResult::Live(hits)) => {
                            section.error = None;
                            section.hits = Some(LiveHits { text: query_text, hits });
                        }
                        Ok(_) => {
                            section.error = Some(CoreError::new(ErrorCode::Internal, "expected live results"));
                            section.hits = None;
                        }
                        Err(error) => {
                            section.error = Some(error);
                            section.hits = None;
                        }
                    }
                }
                view.rebuild_rows();
                cx.notify();
            });
        }));
    }

    pub(super) fn sync_sources(&mut self, sources: &SourcesSlice, cx: &mut Context<Self>) {
        let live: Vec<(SourceId, String, SourceKind)> = sources
            .sources
            .iter()
            .filter(|status| {
                status.config.enabled
                    && status.capabilities.contains(Capabilities::LIVE_SEARCH)
                    && !status.capabilities.contains(Capabilities::INDEXABLE)
            })
            .map(|status| (status.config.id, status.config.name.clone(), status.config.kind))
            .collect();
        let ids: Vec<SourceId> = live.iter().map(|(source, ..)| *source).collect();
        self.live.retain(|section| ids.contains(&section.source));
        if let Filter::Source(source) = self.filter
            && !ids.contains(&source)
        {
            self.filter = Filter::All;
        }
        let mut added = Vec::new();
        for (source, name, kind) in live {
            if let Some(section) = self.live.iter_mut().find(|section| section.source == source) {
                section.name = name;
                section.kind = kind;
            } else {
                self.live.push(LiveSection {
                    source,
                    name,
                    kind,
                    hits: None,
                    error: None,
                    loading: false,
                });
                added.push(source);
            }
        }
        self.live.sort_by_key(|section| {
            ids.iter()
                .position(|source| *source == section.source)
                .unwrap_or(usize::MAX)
        });
        let requested = self.requested.clone();
        let generation = self.generation;
        if !requested.is_empty() && !self.debouncing {
            for source in added {
                if let Some(section) = self.live.iter_mut().find(|section| section.source == source) {
                    section.loading = true;
                    section.error = None;
                }
                self.spawn_live(source, generation, &requested, cx);
            }
        }
        self.rebuild_rows();
    }

    pub(super) fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let count = self.selectable.len();
        if count == 0 {
            return false;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|selected| self.selectable.iter().position(|key| key == selected));
        let next = match (current, delta) {
            (Some(current), step) if step > 0 => (current + step as usize).min(count - 1),
            (Some(current), step) if step < 0 => current.saturating_sub(step.unsigned_abs()),
            (Some(current), _) => current,
            (None, step) if step < 0 => count - 1,
            (None, _) => 0,
        };
        let key = self.selectable[next].clone();
        if let Some(row) = self.rows.iter().position(|row| row.key() == Some(&key)) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        self.selected = Some(key);
        cx.notify();
        true
    }

    pub(super) fn activate_selected(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.selected.clone() else {
            return false;
        };
        if self.debouncing
            || find_item(&self.rows, &key).is_some_and(|item| item.query.as_str() != self.text.trim())
            || !self.selectable.contains(&key)
        {
            return false;
        }
        self.activate(&key, cx);
        true
    }

    pub(super) fn activate(&mut self, key: &ItemKey, cx: &mut Context<Self>) {
        if let ItemKey::ShowAll(part) = key {
            self.choose_filter(*part, cx);
            return;
        }
        let Some(item) = find_item(self.rows.as_slice(), key).cloned() else {
            return;
        };
        self.remember(cx);
        match item.kind {
            ItemKind::Track(track) => play_tracks(&self.ui, track.id),
            ItemKind::Album(album) => open(&self.ui, RouteKind::Album, album.id.0, cx),
            ItemKind::Artist(artist) => open(&self.ui, RouteKind::Artist, artist.id.0, cx),
            ItemKind::Playlist(playlist) => open(&self.ui, RouteKind::Playlist, playlist.id.0, cx),
            ItemKind::Lyric(hit) => self.choose_lyric(&hit),
            ItemKind::Live { source, hit } => match hit.known.as_ref() {
                Some(known) => play_tracks(&self.ui, known.id),
                None => {
                    self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
                        what: PlayTarget::Remote {
                            source,
                            items: vec![hit.track.clone()],
                        },
                        start: Start::First,
                        shuffle: None,
                    }));
                }
            },
        }
    }

    /// Plays a result at once, also an album, an artist or a playlist, which [`Self::activate`] would open.
    pub(super) fn play(&mut self, key: &ItemKey, cx: &mut Context<Self>) {
        let Some(item) = find_item(self.rows.as_slice(), key) else {
            return;
        };
        let what = match &item.kind {
            ItemKind::Album(album) => PlayTarget::Album(album.id),
            ItemKind::Artist(artist) => PlayTarget::Artist(artist.id),
            ItemKind::Playlist(playlist) => PlayTarget::Playlist(playlist.id),
            _ => return self.activate(key, cx),
        };
        self.remember(cx);
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what,
            start: Start::First,
            shuffle: None,
        }));
    }

    fn choose_lyric(&mut self, hit: &LyricHit) {
        let after_play = self.ui.engine.slices().playback.borrow().play;
        let id = hit.track.id;
        play_tracks(&self.ui, id);
        self.pending_seek = hit.start_ms.map(|ms| PendingSeek {
            track: id,
            ms,
            after_play,
        });
    }

    pub(super) fn playback_changed(&mut self, slice: &PlaybackSlice, cx: &mut Context<Self>) {
        let Some(after_play) = self.pending_seek.as_ref().map(|pending| pending.after_play) else {
            return;
        };
        if slice.play == after_play {
            return;
        }
        let Some(pending) = self.pending_seek.take() else {
            return;
        };
        if slice.track.as_ref().is_none_or(|track| track.id != pending.track) {
            return;
        }
        self.ui.engine.dispatch(Intent::Playback(PlaybackIntent::SeekTo {
            ms: pending.ms,
            play: slice.play,
            sequence: 0,
        }));
        cx.notify();
    }

    pub(super) fn toggle_like(&mut self, key: &ItemKey, cx: &mut Context<Self>) {
        let Some(item) = find_item(self.rows.as_slice(), key) else {
            return;
        };
        let (what, on) = match &item.kind {
            ItemKind::Track(track) => (PlayTarget::Tracks(vec![track.id]), !track.state.liked),
            ItemKind::Lyric(hit) => (PlayTarget::Tracks(vec![hit.track.id]), !hit.track.state.liked),
            ItemKind::Live { source, hit } => match &hit.known {
                Some(known) => (PlayTarget::Tracks(vec![known.id]), !known.state.liked),
                None => (
                    PlayTarget::Remote {
                        source: *source,
                        items: vec![hit.track.clone()],
                    },
                    !hit.track.liked.unwrap_or(false),
                ),
            },
            _ => return,
        };
        self.ui
            .engine
            .dispatch(Intent::Library(LibraryIntent::SetLiked { what, on }));
        cx.notify();
    }
}

fn open(ui: &UiCx, kind: RouteKind, id: i64, cx: &mut App) {
    ui.nav.go(
        Route {
            kind,
            id: Some(id),
            text: None,
        },
        cx,
    );
}

fn play_tracks(ui: &UiCx, id: TrackId) {
    ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![id]),
        start: Start::Song { id },
        shuffle: None,
    }));
}
