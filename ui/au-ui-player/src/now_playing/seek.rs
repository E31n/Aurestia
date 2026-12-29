//! Time, seeking, volume and bookmarks on the Now Playing page.

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{Intent, LibraryIntent, PlayStatus, PlaybackSlice, Query, QueryResult};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::Availability;
use au_ui_kit::controls::{SliderEvent, adjust_volume, waveform_shape};
use gpui_kit::{Context, Task, Window};

use super::NowPlaying;
use super::format_time;

/// A stream can become a download without changing the song or restarting playback.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Request {
    track: TrackId,
    play: u64,
    version: Option<VersionId>,
    local: Option<VersionId>,
}

impl Request {
    fn from_slice(slice: &PlaybackSlice) -> Option<Self> {
        let track = slice.track.as_ref()?;
        let local = track
            .versions
            .iter()
            .find(|version| matches!(version.availability, Availability::Local | Availability::Downloaded));
        Some(Self {
            track: track.id,
            play: slice.play,
            version: slice.version,
            local: local.map(|v| v.id),
        })
    }
}

/// Capture these at request time. Completion can race the empty answer.
pub(super) struct Failed {
    request: Request,
    buffered: bool,
    analysed: u32,
}

pub(super) enum Waveform {
    Idle,
    Pending { request: Request, _task: Task<()> },
    Unavailable(Failed),
    Ready(TrackId, Arc<[u8]>),
}

impl Waveform {
    pub(super) fn samples(&self) -> Option<Arc<[u8]>> {
        match self {
            Self::Ready(_, samples) => Some(samples.clone()),
            _ => None,
        }
    }
}

impl NowPlaying {
    pub(super) fn seek_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let (duration, play) = {
            let slice = self.ui.engine.slices().playback.borrow();
            (slice.duration_ms, slice.play)
        };
        if duration == 0 || self.holding.is_some_and(|start| start != play) {
            return;
        }
        self.stop_preview();
        let duration = duration as f32;
        match event {
            SliderEvent::Change(value) => {
                let ms = value.end().clamp(0.0, duration).round() as u32;
                self.holding = Some(play);
                self.playhead.hold(ms);
                self.scheduled_for = None;
                self._tick = None;
            }
            SliderEvent::Release(value) => {
                let ms = value.end().clamp(0.0, duration).round() as u32;
                self.holding = None;
                self.playhead.let_go(ms, self.ui.engine.as_ref());
                self.scheduled_for = None;
            }
        }
        cx.notify();
    }

    pub(super) fn volume_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        if let SliderEvent::Change(value) = event {
            adjust_volume(self.ui.engine.as_ref(), value.end() / 100.0);
            cx.notify();
        }
    }

    /// A slider can lose its mouse-up when the track or layout changes.
    pub(super) fn cancel_stale_drag(&mut self, slice: &PlaybackSlice, visible: bool, cx: &mut Context<Self>) {
        if self.holding.is_some_and(|play| play != slice.play || !visible) {
            self.holding = None;
            self.playhead = au_ui_kit::Playhead::default();
            // Discard the old gesture as well as its preview, so further moves cannot seek the new song.
            self.seek = au_ui_kit::controls::slider_state(0.0, slice.duration_ms.max(1) as f32, 0.0, cx);
            self._seek = cx.subscribe(&self.seek, |view, _, event: &SliderEvent, cx| {
                view.seek_event(event, cx)
            });
        }
    }

    pub(super) fn sync_seek(
        &mut self,
        slice: &PlaybackSlice,
        position: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let max = slice.duration_ms.max(1) as f32;
        if (self.seek.read(cx).max_value() - max).abs() > 0.5 {
            self.seek.update(cx, |state, cx| state.set_max(max, window, cx));
        }
        if self.holding.is_none() {
            let target = position.min(slice.duration_ms) as f32;
            if (self.seek.read(cx).value().end() - target).abs() >= 0.5 {
                self.seek.update(cx, |state, cx| state.set_value(target, window, cx));
            }
        }
    }

    pub(super) fn sync_volume(&mut self, slice: &PlaybackSlice, window: &mut Window, cx: &mut Context<Self>) {
        let shown = slice.dsp.volume;
        if (self.last_volume - shown).abs() > f32::EPSILON {
            self.last_volume = shown;
            let target = (shown * 100.0).clamp(0.0, 100.0);
            if (self.volume.read(cx).value().end() - target).abs() >= 0.5 {
                self.volume.update(cx, |state, cx| state.set_value(target, window, cx));
            }
        }
    }

    pub(super) fn schedule_tick(
        &mut self,
        slice: &PlaybackSlice,
        position: u32,
        now: u64,
        show_time: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview_end = self.preview_end(slice, position);
        let speed = f64::from(slice.dsp.speed);
        let at_end = slice.duration_ms > 0 && position >= slice.duration_ms && slice.loop_range.is_none();
        let ticking = (show_time || preview_end.is_some())
            && slice.status == PlayStatus::Playing
            && slice.duration_ms > 0
            && self.holding.is_none()
            && speed > 0.0
            && window.visibility().is_visible()
            && !at_end;
        if !ticking {
            self.scheduled_for = None;
            self._tick = None;
            return;
        }
        let pos = f64::from(position);
        let next_second = (pos / 1000.0).floor() * 1000.0 + 1000.0;
        let next = preview_end.map_or(next_second, |end| next_second.min(f64::from(end)));
        let wait_ms = ((next - pos).max(0.5) / speed).ceil().max(1.0) as u64;
        let due = now.saturating_add(wait_ms);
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

    pub(super) fn observe_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._visibility.is_none() {
            self._visibility = Some(cx.observe_window_visibility(window, |view, visibility, _window, cx| {
                if !visibility.is_visible() {
                    view.scheduled_for = None;
                    view._tick = None;
                }
                cx.notify();
            }));
        }
    }

    pub(super) fn sync_waveform(&mut self, slice: Option<&PlaybackSlice>, cx: &mut Context<Self>) {
        let Some(request) = slice.and_then(Request::from_slice) else {
            self.waveform = Waveform::Idle;
            return;
        };
        // Keep an in-flight query alive when the last bytes arrive. Only an
        // unsuccessful query needs another chance on completion.
        match &self.waveform {
            Waveform::Ready(track, _) if *track == request.track => return,
            Waveform::Pending { request: old, .. } if *old == request => return,
            _ => {}
        }
        let buffered = slice.is_some_and(|slice| {
            slice
                .buffered
                .iter()
                .any(|span| span.start_ms == 0 && span.end_ms >= slice.duration_ms)
        });
        let analysed = self.ui.engine.slices().library.borrow().analysed;
        if let Waveform::Unavailable(old) = &self.waveform
            && old.request == request
            && (old.buffered || !buffered)
            && old.analysed == analysed
        {
            return;
        }
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Waveform { track: request.track }).await;
            let result = match answer {
                Ok(QueryResult::Waveform(samples)) if !samples.is_empty() => {
                    Waveform::Ready(request.track, waveform_shape(&samples))
                }
                _ => Waveform::Unavailable(Failed {
                    request,
                    buffered,
                    analysed,
                }),
            };
            let _ = view.update(cx, |view, cx| {
                if matches!(view.waveform, Waveform::Pending { request: current, .. } if current == request) {
                    view.waveform = result;
                    cx.notify();
                }
            });
        });
        self.waveform = Waveform::Pending { request, _task: task };
    }

    pub(super) fn sync_bookmarks(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) {
        if self.bookmarks_for == Some(track) {
            return;
        }
        self.bookmarks_for = Some(track);
        self.bookmarks.clear();
        self._bookmarks = None;
        let Some(id) = track else {
            return;
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Bookmarks { track: Some(id) }).await;
            let Ok(QueryResult::Bookmarks(marks)) = answer else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                if view.bookmarks_for == Some(Some(id)) {
                    view.bookmarks = marks;
                    cx.notify();
                }
            });
        });
        self._bookmarks = Some(task);
    }

    pub(super) fn add_bookmark(&mut self, cx: &mut Context<Self>) -> bool {
        let slice = self.ui.engine.slices().playback.borrow().clone();
        let Some(track) = slice.track.as_ref() else {
            return false;
        };
        let ms = self.playhead.at(slice.as_ref(), self.ui.engine.mono_ms());
        let track = track.id;
        self.ui.engine.dispatch(Intent::Library(LibraryIntent::AddBookmark {
            track,
            start_ms: ms,
            end_ms: None,
            label: format_time(ms),
            note: String::new(),
        }));
        cx.notify();
        true
    }
}
