//! Now Playing: the song big, its controls under it, remembered in one of five layouts.

mod background;
mod keys;
mod layout;
mod metrics;
mod page;
mod parts;
mod seek;
mod slots;

use std::sync::{Arc, LazyLock};

use au_contracts::engine::Bookmark;
use au_contracts::ids::TrackId;
use au_contracts::nav::RouteKind;
use au_ui_kit::controls::{SliderEvent, SliderState, slider_state};
use au_ui_kit::{Playhead, Registry, UiCx, follow};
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
        let seek = slider_state(0.0, slice.duration_ms.max(1) as f32, position, cx);
        let config = {
            let settings = ui.engine.slices().settings.borrow();
            settings.ui::<layout::Config>(layout::SETTING).unwrap_or_default()
        };
        let playback = ui.engine.slices().playback.clone();
        let settings = ui.engine.slices().settings.clone();
        let handle = window.window_handle();
        cx.new(|cx| {
            let weak = cx.weak_entity();
            let listener = cx.intercept_keystrokes(move |event, window, cx| {
                keys::handle(&weak, &event.keystroke, handle, window, cx);
            });
            let listen = cx.subscribe(&seek, |view: &mut Self, _, event: &SliderEvent, cx| {
                view.seek_event(event, cx);
            });
            follow(&settings, cx, |view: &mut Self, slice, cx| {
                let next = slice.ui::<layout::Config>(layout::SETTING).unwrap_or_default();
                if next != view.config {
                    view.config = next;
                    cx.notify();
                }
            });
            follow(&playback, cx, |_: &mut Self, _, cx| cx.notify());
            Self {
                ui,
                config,
                slots: slots::Slots::default(),
                backdrop: background::Backdrop::default(),
                seek,
                _seek: listen,
                playhead: Playhead::default(),
                holding: false,
                scheduled_for: None,
                _tick: None,
                _visibility: None,
                bookmarks: Vec::new(),
                bookmarks_for: None,
                _bookmarks: None,
                _keys: listener,
            }
        })
    }
}

pub(super) struct NowPlaying {
    pub(super) ui: UiCx,
    pub(super) config: layout::Config,
    pub(super) slots: slots::Slots,
    pub(super) backdrop: background::Backdrop,
    pub(super) seek: Entity<SliderState>,
    pub(super) _seek: Subscription,
    pub(super) playhead: Playhead,
    pub(super) holding: bool,
    pub(super) scheduled_for: Option<u64>,
    pub(super) _tick: Option<Task<()>>,
    pub(super) _visibility: Option<Subscription>,
    pub(super) bookmarks: Vec<Bookmark>,
    pub(super) bookmarks_for: Option<Option<TrackId>>,
    pub(super) _bookmarks: Option<Task<()>>,
    pub(super) _keys: Subscription,
}
