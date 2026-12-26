//! Now Playing: the calm song screen with Lyrics and Queue opening in a frosted panel beside the cover.

mod customise;
mod keys;
mod layout;
mod metrics;
mod page;
mod parts;
mod seek;
mod slots;
mod trim;

use std::sync::{Arc, LazyLock};

use au_contracts::engine::Bookmark;
use au_contracts::ids::TrackId;
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{SliderEvent, SliderState, slider_state};
use au_ui_kit::{Playhead, Registry, UiCx, follow, follow_when};
use gpui_kit::{App, AppContext as _, Entity, FontFeatures, Subscription, Task, Window};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Player, |_route, ui, window, cx| {
        NowPlaying::new(ui, window, cx).into()
    });
}

pub(super) fn format_time(ms: u32) -> String {
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub(super) fn tabular() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    TABULAR.clone()
}

impl NowPlaying {
    pub(super) fn new(ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let slice = ui.engine.slices().playback.borrow().clone();
        let position = slice.position_at(ui.engine.mono_ms()).min(slice.duration_ms) as f32;
        let last_volume = slice.dsp.volume;
        let seek = slider_state(0.0, slice.duration_ms.max(1) as f32, position, cx);
        let volume = slider_state(0.0, 100.0, (last_volume * 100.0).clamp(0.0, 100.0), cx);
        let config = {
            let settings = ui.engine.slices().settings.borrow();
            settings
                .ui::<layout::Config>(layout::SETTING)
                .map(layout::Config::normalised)
                .unwrap_or_default()
        };
        let playback = ui.engine.slices().playback.clone();
        let queue = ui.engine.slices().queue.clone();
        let lyrics = ui.engine.slices().lyrics.clone();
        let settings = ui.engine.slices().settings.clone();
        let handle = window.window_handle();
        cx.new(|cx| {
            let weak = cx.weak_entity();
            let listener = cx.intercept_keystrokes(move |event, window, cx| {
                keys::handle(&weak, &event.keystroke, handle, window, cx);
            });
            let history = cx.observe(ui.nav.history(), |view: &mut Self, _, cx| {
                view.cancel_trim(cx);
            });
            let seek_sub = cx.subscribe(&seek, |view: &mut Self, _, event: &SliderEvent, cx| {
                view.seek_event(event, cx);
            });
            let volume_sub = cx.subscribe(&volume, |view: &mut Self, _, event: &SliderEvent, cx| {
                view.volume_event(event, cx);
            });
            follow(&settings, cx, |view: &mut Self, slice, cx| {
                let next = slice
                    .ui::<layout::Config>(layout::SETTING)
                    .map(layout::Config::normalised)
                    .unwrap_or_default();
                if next != view.config {
                    view.config = next;
                    cx.notify();
                }
            });
            follow(&playback, cx, |_: &mut Self, _, _| {});
            follow_when(
                &queue,
                cx,
                |old, new| (old.shuffle, old.repeat) != (new.shuffle, new.repeat),
                |_: &mut Self, _, _| {},
            );
            follow_when(
                &lyrics,
                cx,
                |old, new| (old.track, old.state) != (new.track, new.state),
                |_: &mut Self, _, _| {},
            );
            Self {
                ui,
                config,
                slots: slots::Slots::default(),
                area: None,
                seek,
                _seek: seek_sub,
                volume,
                _volume: volume_sub,
                last_volume,
                playhead: Playhead::default(),
                trimming: None,
                _history: history,
                holding: false,
                scheduled_for: None,
                _tick: None,
                _visibility: None,
                bookmarks: Vec::new(),
                bookmarks_for: None,
                _bookmarks: None,
                waveform: None,
                waveform_for: None,
                _waveform: None,
                _keys: listener,
            }
        })
    }
}

struct NowPlaying {
    ui: UiCx,
    config: layout::Config,
    slots: slots::Slots,
    area: Option<gpui_kit::Size<gpui_kit::Pixels>>,
    seek: Entity<SliderState>,
    _seek: Subscription,
    volume: Entity<SliderState>,
    _volume: Subscription,
    last_volume: f32,
    playhead: Playhead,
    trimming: Option<trim::Trimming>,
    _history: Subscription,
    holding: bool,
    scheduled_for: Option<u64>,
    _tick: Option<Task<()>>,
    _visibility: Option<Subscription>,
    bookmarks: Vec<Bookmark>,
    bookmarks_for: Option<Option<TrackId>>,
    _bookmarks: Option<Task<()>>,
    waveform: Option<Arc<[u8]>>,
    waveform_for: Option<TrackId>,
    _waveform: Option<Task<()>>,
    _keys: Subscription,
}
