//! Lyrics view: calm, synced or plain lyrics usable as a page (`RouteKind::Lyrics`) and inside Now Playing.

mod dialogs;
mod menu;
pub mod metrics;
mod page;
mod style;
mod tuning;
mod typography;

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{Intent, LyricsIntent, LyricsSlice};
use au_contracts::ids::TrackId;
use au_contracts::lyrics::LyricsDoc;
use au_contracts::nav::RouteKind;
use au_lyrics::detect::needs_japanese_reading;
use au_lyrics::timing::Timing;
use au_ui_kit::motion::{Preset, spring};
use au_ui_kit::{Playhead, Registry, UiCx, follow};
use gpui_kit::{
    App, AppContext as _, Context, ElementId, Entity, FocusHandle, ScrollHandle, Subscription, Task, WeakEntity, Window,
};

use crate::practice::Practice;

const MANUAL_SCROLL_PAUSE: Duration = Duration::from_secs(4);

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Lyrics, |_route, ui, window, cx| {
        LyricsView::new(ui, window, cx).into()
    });
}

/// The lyrics view. Works as its own page and inside Now Playing's side panel.
pub struct LyricsView {
    pub(super) ui: UiCx,
    pub(super) weak: WeakEntity<Self>,
    pub(super) scroll: ScrollHandle,
    scroll_focus: FocusHandle,
    line_focus: Vec<FocusHandle>,
    _leave_lines: Subscription,
    pub(super) playhead: Playhead,
    pub(super) timing: Option<Timing>,
    doc_ptr: Option<Arc<LyricsDoc>>,
    missing_japanese: bool,
    track: Option<TrackId>,
    manual_search: bool,
    offset_ms: i32,
    drift_percent: i32,
    timing_key: Option<String>,
    tuning: Option<tuning::Tuning>,
    pending_timing: Option<(i32, i32)>,
    timing_timeout: Option<Task<()>>,
    pub(super) following: bool,
    pause_timer: Option<Task<()>>,
    scroll_epoch: usize,
    last_active: Option<usize>,
    needs_snap: bool,
    reflow: bool,
    resume_from_y: Option<f32>,
    scheduled_for: Option<u64>,
    _tick: Option<Task<()>>,
    /// There while somebody practises.
    pub(super) practice: Option<Entity<Practice>>,
    _visibility: Option<Subscription>,
}

impl LyricsView {
    pub fn new(ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        // A part that still repeats has its bar again when somebody comes back.
        let repeats = ui.engine.slices().playback.borrow().loop_range.is_some();
        let practice = repeats.then(|| Practice::new(ui.clone(), window, cx));
        let initial_lyrics = ui.engine.slices().lyrics.borrow().clone();
        let lyrics_rx = ui.engine.slices().lyrics.clone();
        let playback_rx = ui.engine.slices().playback.clone();
        cx.new(|cx| {
            let weak = cx.weak_entity();
            let scroll = ui.nav.keep("lyrics-scroll", cx);
            let scroll_focus = cx.focus_handle();
            let leave_lines = cx.on_focus_out(&scroll_focus, window, |view: &mut Self, _, _, cx| {
                // Keyboard reading stays paused until focus leaves the lyrics.
                if !view.following && view.pause_timer.is_none() {
                    view.on_manual_scroll(cx);
                }
                cx.notify();
            });
            let timing = initial_lyrics
                .doc
                .as_ref()
                .map(|doc| Timing::new(doc.clone(), initial_lyrics.offset_ms));
            follow(&lyrics_rx, cx, |view: &mut Self, slice, cx| {
                view.sync_slice(&slice, cx);
            });
            follow(&playback_rx, cx, |_: &mut Self, _, _| {});
            au_ui_kit::follow_when(
                &ui.engine.slices().settings,
                cx,
                |before, after| typography::Typography::read(before) != typography::Typography::read(after),
                |view: &mut Self, _, _| view.reflow = true,
            );
            Self {
                ui,
                weak,
                scroll,
                scroll_focus,
                line_focus: Vec::new(),
                _leave_lines: leave_lines,
                playhead: Playhead::default(),
                timing,
                doc_ptr: initial_lyrics.doc.clone(),
                missing_japanese: initial_lyrics.doc.as_deref().is_some_and(needs_japanese_reading),
                track: initial_lyrics.track,
                manual_search: false,
                offset_ms: initial_lyrics.offset_ms,
                drift_percent: initial_lyrics.drift_percent,
                timing_key: initial_lyrics.timing_key.clone(),
                tuning: None,
                pending_timing: None,
                timing_timeout: None,
                following: true,
                pause_timer: None,
                scroll_epoch: 0,
                last_active: None,
                needs_snap: true,
                reflow: false,
                resume_from_y: None,
                scheduled_for: None,
                _tick: None,
                practice,
                _visibility: None,
            }
        })
    }

    pub(super) fn offset(&self) -> i32 {
        self.offset_ms
    }

    pub(super) fn is_standalone(&self, cx: &App) -> bool {
        self.ui.nav.current(cx).kind == RouteKind::Lyrics
    }

    pub(super) fn dispatch_lyrics(&mut self, intent: LyricsIntent, cx: &mut Context<Self>) {
        match &intent {
            LyricsIntent::Search { .. } | LyricsIntent::Refetch => self.manual_search = true,
            LyricsIntent::SetText { .. } | LyricsIntent::SetTrackText { .. } | LyricsIntent::Select { .. } => {
                self.manual_search = false
            }
            _ => {}
        }
        self.ui.engine.dispatch(Intent::Lyrics(intent));
        cx.notify();
    }

    pub(super) fn seek_to_line(&mut self, ms: u32, cx: &mut Context<Self>) {
        self.playhead.let_go(ms, self.ui.engine.as_ref());
        self.following = true;
        self.pause_timer = None;
        self.resume_from_y = None;
        self.scheduled_for = None;
        self._tick = None;
        cx.notify();
    }

    pub(super) fn toggle_practice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.practice = match self.practice.take() {
            Some(practice) => {
                practice.read(cx).close();
                None
            }
            None => Some(Practice::new(self.ui.clone(), window, cx)),
        };
        cx.notify();
    }

    /// A press on a line: the song goes there, or while somebody practises, the line repeats.
    pub(super) fn press_line(&mut self, index: usize, start_ms: u32, extend: bool, cx: &mut Context<Self>) {
        let (Some(practice), Some(doc)) = (self.practice.clone(), self.doc_ptr.clone()) else {
            let heard = start_ms.saturating_add_signed(self.offset_ms.saturating_neg());
            let duration = self.ui.engine.slices().playback.borrow().duration_ms;
            return self.seek_to_line(if duration > 0 { heard.min(duration) } else { heard }, cx);
        };
        let offset = self.offset_ms;
        practice.update(cx, |practice, cx| practice.choose(index, extend, &doc, offset, cx));
        self.following = true;
        self.pause_timer = None;
        cx.notify();
    }

    pub(super) fn on_manual_scroll(&mut self, cx: &mut Context<Self>) {
        self.following = false;
        self.resume_from_y = None;
        self.pause_timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(MANUAL_SCROLL_PAUSE).await;
            let _ = view.update(cx, |view, cx| {
                view.resume_following(cx);
            });
        }));
        cx.notify();
    }

    pub(super) fn resume_following(&mut self, cx: &mut Context<Self>) {
        if !self.following {
            self.resume_from_y = Some(f32::from(self.scroll.offset().y));
            self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
        }
        self.following = true;
        self.pause_timer = None;
        cx.notify();
    }

    pub(super) fn sync_slice(&mut self, slice: &LyricsSlice, _cx: &mut Context<Self>) {
        let track_changed = self.track != slice.track;
        if track_changed {
            self.manual_search = false;
        }
        let doc_changed = match (&self.doc_ptr, &slice.doc) {
            (Some(old), Some(new)) => !Arc::ptr_eq(old, new),
            (None, None) => false,
            _ => true,
        };
        // A speed nudge republishes the same version with new timestamps.
        let version_changed =
            track_changed || self.timing_key != slice.timing_key || (doc_changed && slice.timing_key.is_none());
        if version_changed || self.pending_timing == Some((slice.offset_ms, slice.drift_percent)) {
            self.pending_timing = None;
            self.timing_timeout = None;
        }
        if version_changed
            || slice
                .doc
                .as_ref()
                .is_none_or(|doc| doc.sync == au_contracts::lyrics::SyncLevel::None)
        {
            self.tuning = None;
        }
        if !version_changed
            && !doc_changed
            && self.offset_ms == slice.offset_ms
            && self.drift_percent == slice.drift_percent
        {
            return;
        }
        self.track = slice.track;
        if doc_changed {
            // A dictionary switch republishes the current song with a new document.
            // Detect scripts once per document, never on the playback tick.
            self.missing_japanese = slice.doc.as_deref().is_some_and(needs_japanese_reading);
        }
        self.doc_ptr = slice.doc.clone();
        self.offset_ms = slice.offset_ms;
        self.drift_percent = slice.drift_percent;
        self.timing_key.clone_from(&slice.timing_key);
        self.timing = slice.doc.as_ref().map(|doc| Timing::new(doc.clone(), slice.offset_ms));
        self.scheduled_for = None;
        self._tick = None;
        if version_changed {
            self.line_focus.clear();
            self.following = true;
            self.pause_timer = None;
            self.last_active = None;
            self.resume_from_y = None;
            self.needs_snap = true;
        }
    }

    fn reveal_line(&self, index: usize) {
        // Item zero is the top spacer. Leave room for the floating Back to now button.
        let Some(row) = self.scroll.bounds_for_item(index + 1) else {
            self.scroll.scroll_to_item(index + 1);
            return;
        };
        let bounds = self.scroll.bounds();
        let offset = self.scroll.offset().y;
        let bottom = bounds.bottom() - gpui_kit::px(64.0);
        let target = (bottom - row.bottom()).min(offset).max(bounds.top() - row.top());
        page::set_scroll_offset(
            self,
            f32::from(target).clamp(-f32::from(self.scroll.max_offset().y), 0.0),
        );
    }

    pub(super) fn sync_scroll(
        &mut self,
        active_index: Option<usize>,
        synced: bool,
        reduce_motion: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !synced {
            return;
        }
        let container = self.scroll.bounds();
        let container_h = f32::from(container.size.height);
        if container_h <= 1.0 {
            self.needs_snap = true;
            return;
        }
        if std::mem::take(&mut self.reflow) {
            self.needs_snap = true;
            // The new font and spacers take effect in prepaint. Anchor again using those row bounds.
            let weak = self.weak.clone();
            window.on_next_frame(move |_, cx| {
                let _ = weak.update(cx, |view, cx| {
                    view.needs_snap = true;
                    cx.notify();
                });
            });
        }

        if !self.following {
            self.last_active = active_index;
            return;
        }

        let target_y = match active_index {
            Some(index) => {
                let Some(line_bounds) = self.scroll.bounds_for_item(index + 1) else {
                    self.needs_snap = true;
                    return;
                };
                let max_offset = f32::from(self.scroll.max_offset().y);
                metrics::active_anchor_y(
                    f32::from(container.top()),
                    container_h,
                    f32::from(line_bounds.top()),
                    f32::from(line_bounds.size.height),
                    max_offset,
                )
            }
            None => 0.0,
        };

        self.last_active = active_index;

        if let Some(from_y) = self.resume_from_y.take() {
            if reduce_motion {
                self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
                let _ = spring(
                    ElementId::from(("lyrics-scroll", self.scroll_epoch)),
                    target_y,
                    Preset::Smooth,
                    window,
                    cx,
                );
                page::set_scroll_offset(self, target_y);
            } else {
                // Prime the fresh spring epoch at the manual scroll offset before gliding to target on next frame.
                let _ = spring(
                    ElementId::from(("lyrics-scroll", self.scroll_epoch)),
                    from_y,
                    Preset::Smooth,
                    window,
                    cx,
                );
                let weak = self.weak.clone();
                window.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |_, cx| cx.notify());
                });
            }
            self.needs_snap = false;
            return;
        }

        if self.needs_snap || reduce_motion {
            self.needs_snap = false;
            self.scroll_epoch = self.scroll_epoch.wrapping_add(1);
            let _ = spring(
                ElementId::from(("lyrics-scroll", self.scroll_epoch)),
                target_y,
                Preset::Smooth,
                window,
                cx,
            );
            page::set_scroll_offset(self, target_y);
            return;
        }

        let current_y = spring(
            ElementId::from(("lyrics-scroll", self.scroll_epoch)),
            target_y,
            Preset::Smooth,
            window,
            cx,
        );
        page::set_scroll_offset(self, current_y);
    }

    pub(super) fn schedule_tick(&mut self, wait_ms: u64, now_ms: u64, cx: &mut Context<Self>) {
        let due = now_ms.saturating_add(wait_ms);
        if self.scheduled_for == Some(due) {
            return;
        }
        self.scheduled_for = Some(due);
        let task = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(wait_ms)).await;
            let _ = view.update(cx, |view, cx| {
                view.scheduled_for = None;
                cx.notify();
            });
        });
        self._tick = Some(task);
    }

    pub(super) fn cancel_tick(&mut self) {
        self.scheduled_for = None;
        self._tick = None;
    }

    pub(super) fn observe_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._visibility.is_none() {
            self._visibility = Some(cx.observe_window_visibility(window, |view, visibility, _window, cx| {
                if !visibility.is_visible() {
                    view.cancel_tick();
                }
                cx.notify();
            }));
        }
    }
}
