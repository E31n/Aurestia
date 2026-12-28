//! State, sliders, tick scheduling, cover loading and layout actions of the player strip.

use std::time::Duration;

use au_contracts::engine::{
    CoverData, Intent, PlayStatus, PlaybackSlice, Query, QueryResult, SettingKey, SettingsIntent,
};
use au_contracts::ids::{CoverId, TrackId};
use au_ui_kit::controls::{SliderEvent, SliderState, slider_state};
use au_ui_kit::motion::{Preset, Reveal};
use au_ui_kit::{Playhead, UiCx, follow};
use gpui_kit::{Context, Entity, FocusHandle, SharedString, Subscription, Task, Window};

use super::layout::{BarButton, BarLayout, BarStyle, SETTING};

pub struct PlayerBar {
    pub(super) ui: UiCx,
    pub(super) layout: BarLayout,
    pub(super) seek: Entity<SliderState>,
    pub(super) volume: Entity<SliderState>,
    pub(super) seek_hovered: bool,
    pub(super) edge_focus: FocusHandle,
    playhead: Playhead,
    held_play: Option<u64>,
    last_volume: f32,
    scheduled_for: Option<u64>,
    _tick: Option<Task<()>>,
    pub(super) visibility: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
    shown_track: Option<TrackId>,
    song: Reveal,
    cover_for: Option<Option<CoverId>>,
    pub(super) cover_path: Option<SharedString>,
    _cover_task: Option<Task<()>>,
}

impl PlayerBar {
    pub(crate) fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let slice = ui.engine.slices().playback.borrow().clone();
        let layout = {
            let settings = ui.engine.slices().settings.borrow();
            BarLayout::from_settings(settings.as_ref())
        };
        let position = slice.position_at(ui.engine.mono_ms()).min(slice.duration_ms) as f32;
        let duration = slice.duration_ms.max(1) as f32;
        let volume = (slice.dsp.volume * 100.0).clamp(0.0, 100.0);
        let seek = slider_state(0.0, duration, position, cx);
        let volume_state = slider_state(0.0, 100.0, volume, cx);
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(ui.nav.history(), |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(&seek, |bar: &mut Self, _, event: &SliderEvent, cx| {
            bar.seek_event(event, cx);
        }));
        subscriptions.push(
            cx.subscribe(&volume_state, |bar: &mut Self, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    let value = (value.end() / 100.0).clamp(0.0, 1.0);
                    super::set_volume(&bar.ui, value);
                    cx.notify();
                }
            }),
        );
        follow(&ui.engine.slices().playback, cx, |_: &mut Self, _, cx| cx.notify());
        au_ui_kit::follow_when(
            &ui.engine.slices().library,
            cx,
            |a, b| (a.tracks == 0) != (b.tracks == 0),
            |_: &mut Self, _, _| {},
        );
        follow(&ui.engine.slices().queue, cx, |_: &mut Self, _, cx| cx.notify());
        follow(&ui.engine.slices().settings, cx, |bar: &mut Self, settings, cx| {
            let next = BarLayout::from_settings(&settings);
            if next != bar.layout {
                bar.layout = next;
                cx.notify();
            }
        });
        Self {
            ui,
            layout,
            seek,
            volume: volume_state,
            seek_hovered: false,
            edge_focus: cx.focus_handle().tab_stop(true),
            playhead: Playhead::default(),
            held_play: None,
            last_volume: slice.dsp.volume,
            scheduled_for: None,
            _tick: None,
            visibility: None,
            _subscriptions: subscriptions,
            shown_track: slice.track.as_ref().map(|track| track.id),
            song: Reveal::default(),
            cover_for: None,
            cover_path: None,
            _cover_task: None,
        }
    }

    pub(super) fn observe_visibility(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visibility.is_none() {
            self.visibility = Some(cx.observe_window_visibility(window, |bar, visibility, _window, cx| {
                if !visibility.is_visible() {
                    bar.scheduled_for = None;
                    bar._tick = None;
                }
                cx.notify();
            }));
        }
    }

    pub(super) fn position(&mut self, slice: &PlaybackSlice, now: u64) -> u32 {
        // A track change or buffering may remove the slider before it sends Release.
        if let Some(play) = self.held_play
            && (play != slice.play || !can_seek(slice))
        {
            self.held_play = None;
            self.playhead = Playhead::default();
        }
        self.playhead.at(slice, now)
    }

    fn seek_event(&mut self, event: &SliderEvent, cx: &mut Context<Self>) {
        let (play, duration) = {
            let slice = self.ui.engine.slices().playback.borrow();
            if !can_seek(&slice) {
                return;
            }
            (slice.play, slice.duration_ms as f32)
        };
        match event {
            SliderEvent::Change(value) => {
                let ms = value.end().clamp(0.0, duration).round() as u32;
                self.held_play = Some(play);
                self.playhead.hold(ms);
                self.scheduled_for = None;
                self._tick = None;
            }
            SliderEvent::Release(value) => {
                let ms = value.end().clamp(0.0, duration).round() as u32;
                if self.held_play.take() != Some(play) {
                    return;
                }
                self.playhead.let_go(ms, self.ui.engine.as_ref());
                self.scheduled_for = None;
            }
        }
        cx.notify();
    }

    pub(super) fn sync_sliders(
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
        if self.held_play.is_none() {
            let target = if slice.duration_ms == 0 {
                0.0
            } else {
                position.min(slice.duration_ms) as f32
            };
            if (self.seek.read(cx).value().end() - target).abs() >= 0.5 {
                self.seek.update(cx, |state, cx| state.set_value(target, window, cx));
            }
        }
        if (self.last_volume - slice.dsp.volume).abs() > f32::EPSILON {
            self.last_volume = slice.dsp.volume;
            let target = (slice.dsp.volume * 100.0).clamp(0.0, 100.0);
            if (self.volume.read(cx).value().end() - target).abs() >= 0.5 {
                self.volume.update(cx, |state, cx| state.set_value(target, window, cx));
            }
        }
    }

    /// A new frame only when the seconds of the shown time change: once a second while playing, never while
    /// paused, hidden or held.
    pub(super) fn schedule_tick(
        &mut self,
        slice: &PlaybackSlice,
        position: u32,
        now: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let speed = f64::from(slice.dsp.speed);
        // Neither unknown lengths nor unacknowledged seeks advance between slices.
        // Re-arming a timer at e.g. 0:00.999 would otherwise wake every millisecond.
        let at_end = position >= slice.duration_ms && slice.loop_range.is_none();
        let ticking = slice.status == PlayStatus::Playing
            && self.held_play.is_none()
            && slice.duration_ms > 0
            && position == slice.position_at(now)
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
        let wait_ms = ((next_second - pos).max(0.5) / speed).ceil().max(1.0) as u64;
        let due = now.saturating_add(wait_ms);
        if self.scheduled_for == Some(due) {
            return;
        }
        self.scheduled_for = Some(due);
        let task = cx.spawn(async move |bar, cx| {
            cx.background_executor().timer(Duration::from_millis(wait_ms)).await;
            let _ = bar.update(cx, |bar, cx| {
                bar.scheduled_for = None;
                cx.notify();
            });
        });
        self._tick = Some(task);
    }

    pub(super) fn song_motion(
        &mut self,
        slice: &PlaybackSlice,
        travel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> f32 {
        let track = slice.track.as_ref().map(|track| track.id);
        if self.shown_track != track {
            self.shown_track = track;
            self.song.advance();
        }
        self.song.remaining("shell-song", Preset::Snappy, travel, window, cx)
    }

    pub(super) fn sync_cover(&mut self, cover: Option<CoverId>, cx: &mut Context<Self>) {
        if self.cover_for == Some(cover) {
            return;
        }
        self.cover_for = Some(cover);
        self.cover_path = None;
        self._cover_task = None;
        let Some(id) = cover else {
            return;
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |bar, cx| {
            let query = Query::Cover { id, px: 96 };
            let answer = engine.query(query).await;
            let Ok(QueryResult::Cover(cover)) = answer else {
                return;
            };
            let CoverData::Path(path) = cover else {
                return;
            };
            let _ = bar.update(cx, |bar, cx| {
                if bar.cover_for == Some(Some(id)) {
                    bar.cover_path = Some(path.into());
                    cx.notify();
                }
            });
        });
        self._cover_task = Some(task);
    }

    pub(super) fn set_seek_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.seek_hovered != hovered {
            self.seek_hovered = hovered;
            cx.notify();
        }
    }

    pub(super) fn adjust_volume_by(&mut self, delta: f32, cx: &mut Context<Self>) {
        let current = self.ui.engine.slices().playback.borrow().dsp.volume;
        let value = (current + delta).clamp(0.0, 1.0);
        if (value - current).abs() > f32::EPSILON {
            super::set_volume(&self.ui, value);
            cx.notify();
        }
    }

    pub(super) fn set_style(&mut self, style: BarStyle, cx: &mut Context<Self>) {
        if self.layout.style == style {
            return;
        }
        self.layout.style = style;
        self.save_layout();
        cx.notify();
    }

    pub(super) fn toggle_tint(&mut self, cx: &mut Context<Self>) {
        self.layout.tint = !self.layout.tint;
        self.save_layout();
        cx.notify();
    }

    pub(super) fn toggle_remaining(&mut self, cx: &mut Context<Self>) {
        self.layout.remaining = !self.layout.remaining;
        self.save_layout();
        cx.notify();
    }

    pub(super) fn toggle_button(&mut self, button: BarButton, cx: &mut Context<Self>) {
        self.layout.toggle_button(button);
        self.save_layout();
        cx.notify();
    }

    pub(super) fn reset_layout(&mut self, cx: &mut Context<Self>) {
        self.layout = BarLayout::default();
        self.save_layout();
        cx.notify();
    }

    fn save_layout(&self) {
        let Some(value) = self.layout.to_value() else {
            tracing::warn!("the player bar layout cannot be saved");
            return;
        };
        self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(SETTING.to_owned()),
            value,
        }));
    }
}

fn can_seek(slice: &PlaybackSlice) -> bool {
    slice.track.is_some()
        && slice.duration_ms > 0
        && !matches!(slice.status, PlayStatus::Loading | PlayStatus::Buffering)
}
