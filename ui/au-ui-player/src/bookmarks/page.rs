//! The bookmarks page: every saved moment, filtered by song, with add, edit, jump and undo.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use au_contracts::engine::{
    Bookmark, Intent, LibraryIntent, PlayTarget, PlaybackIntent, PlaybackSlice, Query, QueryResult, QueueIntent, Start,
};
use au_contracts::ids::{BookmarkId, TrackId};
use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, IconName, button, empty_state, field_state};
use au_ui_kit::{Tokens, UiCx, follow, follow_when, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task,
    TestSupportExt as _, Window, div, px, text, uniform_list,
};

use super::rows::loading_rows;
use crate::format_time;

pub(super) fn open(_route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let label_input = field_state(t!("bookmarks.label-placeholder"), window, cx);
    let note_input = field_state(t!("bookmarks.note-placeholder"), window, cx);
    cx.new(|cx| BookmarksView::new(ui, label_input, note_input, cx)).into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filter {
    All,
    Current,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FormMode {
    Add,
    Edit(BookmarkId),
}

pub(super) struct Form {
    pub(super) mode: FormMode,
    pub(super) track: TrackId,
    pub(super) start_ms: u32,
    pub(super) end_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PendingSeek {
    pub(super) track: TrackId,
    pub(super) ms: u32,
    pub(super) after_play: u64,
}

pub(super) struct BookmarksView {
    pub(super) ui: UiCx,
    pub(super) filter: Filter,
    pub(super) bookmarks: Option<Vec<Bookmark>>,
    pub(super) titles: BTreeMap<TrackId, String>,
    pub(super) current_track: Option<TrackId>,
    pub(super) revision: u64,
    pub(super) generation: u64,
    pub(super) form: Option<Form>,
    pub(super) last_removed: Option<Bookmark>,
    pub(super) label_input: Entity<InputState>,
    pub(super) note_input: Entity<InputState>,
    pub(super) pending_seek: Option<PendingSeek>,
    pub(super) _task: Option<Task<()>>,
    pub(super) _input: Subscription,
}

impl BookmarksView {
    fn new(ui: UiCx, label_input: Entity<InputState>, note_input: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let playback = ui.engine.slices().playback.borrow().clone();
        let current_track = playback.track.as_ref().map(|track| track.id);
        let mut titles = BTreeMap::new();
        if let Some(track) = &playback.track {
            titles.insert(track.id, track.title.clone());
        }
        let events = cx.subscribe(&label_input, |view: &mut Self, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_form(cx);
            }
        });
        let mut view = Self {
            ui,
            filter: Filter::All,
            bookmarks: None,
            titles,
            current_track,
            revision,
            generation: 0,
            form: None,
            last_removed: None,
            label_input,
            note_input,
            pending_seek: None,
            _task: None,
            _input: events,
        };
        let library = view.ui.engine.slices().library.clone();
        follow(&library, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        let playback = view.ui.engine.slices().playback.clone();
        follow_when(
            &playback,
            cx,
            |old, new| old.play != new.play || old.track != new.track,
            |view: &mut Self, slice, cx| view.on_playback(slice, cx),
        );
        view.load(cx);
        view
    }

    fn on_playback(&mut self, slice: Arc<PlaybackSlice>, cx: &mut Context<Self>) {
        let mut changed = false;
        if let Some(track) = &slice.track
            && self
                .bookmarks
                .as_ref()
                .is_none_or(|marks| marks.iter().any(|mark| mark.track == track.id))
        {
            let known = self
                .titles
                .get(&track.id)
                .is_some_and(|title| title.as_str() == track.title.as_str());
            if !known {
                self.titles.insert(track.id, track.title.clone());
                changed = true;
            }
        }
        if let Some(pending) = self.pending_seek
            && slice.play != pending.after_play
        {
            self.pending_seek = None;
            if slice.track.as_ref().is_some_and(|track| track.id == pending.track) {
                self.ui.engine.dispatch(Intent::Playback(PlaybackIntent::SeekTo {
                    ms: pending.ms,
                    play: slice.play,
                    sequence: 0,
                }));
            }
        }
        let next_track = slice.track.as_ref().map(|track| track.id);
        if self.current_track != next_track {
            self.current_track = next_track;
            changed = true;
            if self.filter == Filter::Current {
                self.bookmarks = None;
                self.load(cx);
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(super) fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        if filter == self.filter {
            return;
        }
        self.filter = filter;
        self.bookmarks = None;
        self.load(cx);
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let track = match self.filter {
            Filter::All => None,
            Filter::Current => self.current_track,
        };
        if self.filter == Filter::Current && track.is_none() {
            self.bookmarks = Some(Vec::new());
            self._task = None;
            cx.notify();
            return;
        }
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let marks = match engine.query(Query::Bookmarks { track }).await {
                Ok(QueryResult::Bookmarks(list)) => Some(list),
                _ => None,
            };
            let tracks = match &marks {
                Some(list) if !list.is_empty() => {
                    let ids: Vec<TrackId> = list
                        .iter()
                        .map(|mark| mark.track)
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect();
                    Some(engine.query(Query::TracksByIds { ids }).await)
                }
                _ => None,
            };
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                match marks {
                    Some(list) => {
                        let ids: BTreeSet<_> = list.iter().map(|mark| mark.track).collect();
                        view.titles.retain(|id, _| ids.contains(id));
                        if let Some(Ok(QueryResult::Tracks(page))) = tracks {
                            for track in page.items {
                                view.titles.insert(track.id, track.title);
                            }
                        }
                        view.bookmarks = Some(list);
                    }
                    None => {
                        if view.bookmarks.is_none() {
                            view.bookmarks = Some(Vec::new());
                        }
                    }
                }
                cx.notify();
            });
        });
        self._task = Some(task);
    }

    pub(super) fn begin_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let Some(track) = slice.track.as_ref() else {
            return;
        };
        let position = slice.position_at(self.ui.engine.mono_ms());
        let label = t!("bookmarks.default-label", time = format_time(position)).to_string();
        self.label_input
            .update(cx, |state, cx| state.set_value(label, window, cx));
        self.note_input.update(cx, |state, cx| state.set_value("", window, cx));
        let handle = self.label_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.form = Some(Form {
            mode: FormMode::Add,
            track: track.id,
            start_ms: position,
            end_ms: None,
        });
        cx.notify();
    }

    pub(super) fn begin_edit(&mut self, mark: &Bookmark, window: &mut Window, cx: &mut Context<Self>) {
        self.label_input
            .update(cx, |state, cx| state.set_value(mark.label.clone(), window, cx));
        self.note_input
            .update(cx, |state, cx| state.set_value(mark.note.clone(), window, cx));
        let handle = self.label_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.form = Some(Form {
            mode: FormMode::Edit(mark.id),
            track: mark.track,
            start_ms: mark.start_ms,
            end_ms: mark.end_ms,
        });
        cx.notify();
    }

    pub(super) fn save_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.take() else {
            return;
        };
        let label_raw = self.label_input.read(cx).value().to_string();
        let note = self.note_input.read(cx).value().to_string();
        let label_value = label_raw.trim().to_string();
        let fallback = t!("bookmarks.default-label", time = format_time(form.start_ms)).to_string();
        let label = if label_value.is_empty() { fallback } else { label_value };
        match form.mode {
            FormMode::Add => self.ui.engine.dispatch(Intent::Library(LibraryIntent::AddBookmark {
                track: form.track,
                start_ms: form.start_ms,
                end_ms: form.end_ms,
                label,
                note,
            })),
            FormMode::Edit(id) => {
                self.ui
                    .engine
                    .dispatch(Intent::Library(LibraryIntent::EditBookmark { id, label, note }))
            }
        }
        cx.notify();
    }

    pub(super) fn cancel_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    pub(super) fn jump(&mut self, mark: &Bookmark, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        if slice.track.as_ref().is_some_and(|track| track.id == mark.track) {
            let sequence = self.ui.engine.next_seek_sequence();
            self.ui.engine.dispatch(Intent::Playback(PlaybackIntent::SeekTo {
                ms: mark.start_ms,
                play: slice.play,
                sequence,
            }));
        } else {
            self.pending_seek = Some(PendingSeek {
                track: mark.track,
                ms: mark.start_ms,
                after_play: slice.play,
            });
            self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(vec![mark.track]),
                start: Start::First,
                shuffle: None,
            }));
        }
        cx.notify();
    }

    pub(super) fn remove(&mut self, mark: &Bookmark, cx: &mut Context<Self>) {
        self.ui
            .engine
            .dispatch(Intent::Library(LibraryIntent::RemoveBookmark { id: mark.id }));
        if let Some(list) = &mut self.bookmarks {
            list.retain(|item| item.id != mark.id);
        }
        if self
            .form
            .as_ref()
            .is_some_and(|form| form.mode == FormMode::Edit(mark.id))
        {
            self.form = None;
        }
        self.last_removed = Some(mark.clone());
        cx.notify();
    }

    pub(super) fn undo_remove(&mut self, cx: &mut Context<Self>) {
        let Some(mark) = self.last_removed.take() else {
            return;
        };
        self.ui.engine.dispatch(Intent::Library(LibraryIntent::AddBookmark {
            track: mark.track,
            start_ms: mark.start_ms,
            end_ms: mark.end_ms,
            label: mark.label,
            note: mark.note,
        }));
        cx.notify();
    }
}

impl Render for BookmarksView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = self.bookmarks.as_ref().map(Vec::len).unwrap_or(0);
        let add_button = button("bookmarks-add", t!("bookmarks.add"))
            .primary()
            .icon(IconName::Bookmark)
            .disabled(self.current_track.is_none())
            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| view.begin_add(window, cx)));
        let mut page = v_flex()
            .size_full()
            .gap_4()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_end()
                    .flex_wrap()
                    .justify_between()
                    .gap_4()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(text!(id = "bookmarks-title", t!("bookmarks.title"))),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(tokens.ink_muted)
                                    .child(text!(id = "bookmarks-count", t!("bookmarks.count", count = count))),
                            ),
                    )
                    .child(add_button),
            )
            .child(self.filters(cx));
        if self.form.is_some() {
            page = page.child(self.form_view(&tokens, cx));
        }
        if let Some(undo) = self.undo_bar(&tokens, cx) {
            page = page.child(undo);
        }
        let body = self.body(cx);
        page.child(div().flex_1().min_h_0().w_full().child(body))
    }
}

impl BookmarksView {
    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.bookmarks {
            None => loading_rows(),
            Some(list) if list.is_empty() => empty_state(
                IconName::Bookmark,
                t!("bookmarks.empty-title"),
                t!("bookmarks.empty-help"),
            )
            .into_any_element(),
            Some(list) => div()
                .id("bookmarks-list")
                .test_support()
                .size_full()
                .child(
                    uniform_list(
                        "bookmarks-scroll",
                        list.len(),
                        cx.processor(|view, range: Range<usize>, window, cx| {
                            let tokens = *Tokens::get(cx);
                            let Some(marks) = &view.bookmarks else {
                                return Vec::new();
                            };
                            range
                                .filter_map(|index| {
                                    let mark = marks.get(index)?;
                                    let focus =
                                        window.use_keyed_state(("bookmark-focus", mark.id.0 as u64), cx, |_, cx| {
                                            cx.focus_handle().tab_stop(true)
                                        });
                                    Some(view.row(mark, focus.read(cx).clone(), &tokens, window, cx))
                                })
                                .collect()
                        }),
                    )
                    .size_full(),
                )
                .into_any_element(),
        }
    }
}
