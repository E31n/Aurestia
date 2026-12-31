//! The standalone visualiser and an explicitly expanded Now Playing panel can cover the shell.

mod chooser;
mod controls;
mod layout;
mod options;
mod overlay;
mod prefs;
mod stage;
mod transport;

use std::time::Duration;

use au_contracts::engine::PlayStatus;
use au_contracts::ids::{CoverId, TrackId, VersionId};
use au_contracts::model::AudioFormat;
use au_contracts::nav::RouteKind;
use au_ui_kit::visualizer::Kind;
use au_ui_kit::{Registry, UiCx, follow_when};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, KeyDownEvent, Keystroke, PlatformInput, Subscription, Task, Window,
};

use self::options::Options;
use self::prefs::Prefs;

const IDLE: Duration = Duration::from_secs(2);
const FADE: Duration = Duration::from_millis(320);
const HIDE_POINTER: &str = "visualizer-hide-pointer";

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Visualizer, |route, ui, window, cx| {
        cx.new(|cx| Visualizer::new(ui, Mode::Standalone, route.text.as_deref(), window, cx))
            .into()
    });
}

pub(crate) fn embedded(ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| Visualizer::new(ui, Mode::Embedded, None, window, cx))
        .into()
}

pub(crate) fn handles_key(panel: &AnyView, key: &str, window: &Window, cx: &App) -> bool {
    panel
        .clone()
        .downcast::<Visualizer>()
        .is_ok_and(|view| view.read(cx).handles_key(key, window))
}

pub(crate) fn close_panel(panel: AnyView, window: &Window, cx: &App) {
    if let Ok(view) = panel.downcast::<Visualizer>()
        && view.read(cx).panel_fullscreen == Some(false)
        && window.is_fullscreen()
    {
        window.toggle_fullscreen();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Standalone,
    Embedded,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PlaybackKey {
    play: u64,
    cover: Option<CoverId>,
    track: Option<TrackId>,
    version: Option<VersionId>,
    duration_ms: u32,
    format: Option<AudioFormat>,
    output_rate: Option<u32>,
    transcoded: bool,
    status: PlayStatus,
    still_position: Option<u32>,
}

impl PlaybackKey {
    fn from_slice(slice: &au_contracts::engine::PlaybackSlice) -> Self {
        Self {
            play: slice.play,
            cover: slice.track.as_ref().and_then(|t| t.cover),
            track: slice.track.as_ref().map(|t| t.id),
            version: slice.version,
            duration_ms: slice.duration_ms,
            format: slice.format,
            output_rate: slice.output.as_ref().and_then(|d| d.sample_rate_hz),
            transcoded: slice.transcoded,
            status: slice.status,
            still_position: (slice.status != PlayStatus::Playing).then_some(slice.position_ms),
        }
    }
}

struct Visualizer {
    ui: UiCx,
    mode: Mode,
    /// Some only while the panel is expanded. Remember whether the app
    /// was already fullscreen, so collapsing it restores the host window.
    panel_fullscreen: Option<bool>,
    style: Kind,
    prefs: Prefs,
    shell_bar: bool,
    details: Option<overlay::Details>,
    scene: stage::Scene,
    choosing: bool,
    chooser_button: gpui_kit::FocusHandle,
    options_button: gpui_kit::FocusHandle,
    selected_choice: gpui_kit::FocusHandle,
    choices_scroll: gpui_kit::ScrollHandle,
    options: Option<Options>,
    seek: Option<transport::Seek>,
    /// A slider is still being moved.
    unsaved: bool,
    hidden: bool,
    dimming: bool,
    last_input_ms: u64,
    timeout: Option<Task<()>>,
    lyric_tick: Option<Task<()>>,
    lyric_width: overlay::LyricWidth,
    _playback: Task<()>,
    _lyrics: Task<()>,
    _keys: Subscription,
    _visibility: Subscription,
    _bounds: Subscription,
}

impl Visualizer {
    fn on_current_route(&self, cx: &App) -> bool {
        let route = match self.mode {
            Mode::Standalone => RouteKind::Visualizer,
            Mode::Embedded => RouteKind::Player,
        };
        self.ui.nav.current(cx).kind == route
    }

    fn fullscreen(&self, window: &Window) -> bool {
        window.is_fullscreen() && (self.mode == Mode::Standalone || self.panel_fullscreen.is_some())
    }

    // Now Playing intercepts keys first. Both interceptors must agree on who owns Escape.
    fn handles_key(&self, key: &str, window: &Window) -> bool {
        self.mode == Mode::Standalone
            || self.fullscreen(window)
            || (key == "escape" && (self.choosing || self.options.is_some()))
    }

    fn new(ui: UiCx, mode: Mode, route_style: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (style, prefs) = prefs::load(&ui, route_style);
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let key = &event.keystroke;
            if key.key == HIDE_POINTER {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if window.default_prevented()
                || au_ui_kit::player_keys::in_popup(event)
                || au_ui_kit::player_keys::control_owns_key(event)
                || window.has_focused_input(cx)
                || window.has_active_dialog(cx)
                || window.has_active_sheet(cx)
            {
                return;
            }
            let handled = weak.update(cx, |view, cx| {
                use au_ui_kit::player_keys::{self, Action};
                if !view.on_current_route(cx) {
                    return false;
                }
                let action = player_keys::action(&view.ui, key, cx);
                if !view.handles_key(&key.key, window)
                    && !matches!(
                        action,
                        Some(
                            Action::Fullscreen
                                | Action::NextStyle
                                | Action::PreviousStyle
                                | Action::ChooseStyle
                                | Action::OverlayLyrics
                                | Action::Options
                                | Action::Information
                        )
                    )
                {
                    return false;
                }
                // There the arrows move a slider.
                let inside = view
                    .options
                    .as_ref()
                    .is_some_and(|options| options.focus.contains_focused(window, cx));
                match key.key.as_str() {
                    "escape" if !key.modifiers.modified() => {
                        if view.choosing {
                            view.toggle_chooser(window, cx);
                        } else if view.options.is_some() {
                            view.toggle_options(window, cx);
                        } else if view.fullscreen(window) {
                            view.toggle(window, cx);
                        } else {
                            return false;
                        }
                    }
                    "tab" if !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform => {
                        view.reveal(window, cx);
                        return false;
                    }
                    _ => match action {
                        Some(Action::ChooseStyle) => view.toggle_chooser(window, cx),
                        Some(Action::Options) => view.toggle_options(window, cx),
                        Some(Action::Fullscreen) => view.toggle(window, cx),
                        _ if inside => return false,
                        Some(Action::PreviousStyle) => view.step(false, window, cx),
                        Some(Action::NextStyle) => view.step(true, window, cx),
                        Some(Action::Information) => view.toggle_info(window, cx),
                        Some(Action::OverlayLyrics) => view.toggle_lyrics(window, cx),
                        _ => return false,
                    },
                }
                true
            });
            if matches!(handled, Ok(true)) {
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        if mode == Mode::Embedded {
            // Back or a sidebar destination can replace the whole page without closing its slot.
            cx.observe_in(ui.nav.history(), window, |view, _, window, cx| {
                if !view.on_current_route(cx) && view.panel_fullscreen.take() == Some(false) && window.is_fullscreen() {
                    window.toggle_fullscreen();
                }
            })
            .detach();
        }
        let bounds = cx.observe_window_bounds(window, |view, window, cx| {
            // The window manager can leave fullscreen independently of the pill.
            if !window.is_fullscreen() && view.panel_fullscreen.take().is_some() {
                view.timeout = None;
                view.hidden = false;
                view.dimming = false;
                cx.notify();
            }
        });
        let visibility = cx.observe_window_visibility(window, |view, visibility, window, cx| {
            view.timeout = None;
            view.hidden = false;
            view.dimming = false;
            view.sync_lyric_tick(window, cx);
            if visibility.is_visible() {
                cx.notify();
            }
        });
        // Watch track, quality and status changes without redrawing on every position tick.
        let mut playback = ui.engine.slices().playback.clone();
        let mut snapshot = playback.borrow_and_update().clone();
        let mut previous = PlaybackKey::from_slice(&snapshot);
        let playback_task = cx.spawn_in(window, async move |view, cx| {
            while playback.changed().await.is_ok() {
                let current = playback.borrow_and_update().clone();
                let next = PlaybackKey::from_slice(&current);
                let tags_changed = snapshot
                    .track
                    .as_ref()
                    .zip(current.track.as_ref())
                    .is_some_and(|(a, b)| a.title != b.title || a.artists != b.artists || a.album != b.album);
                let position_changed =
                    current.position_ms != snapshot.position_ms || current.seek_sequence != snapshot.seek_sequence;
                let clock_changed = current.seek_sequence != snapshot.seek_sequence
                    || current.dsp.speed != snapshot.dsp.speed
                    || current.loop_range != snapshot.loop_range
                    || current.position_ms.abs_diff(snapshot.position_at(current.at_mono_ms)) > 100;
                if next == previous && !tags_changed && !position_changed && !clock_changed {
                    continue;
                }
                snapshot = current;
                let old = previous;
                previous = next;
                let _ = view.update_in(cx, |view, window, cx| {
                    if clock_changed
                        || next.duration_ms != old.duration_ms
                        || next.status != old.status
                        || next.track != old.track
                        || next.play != old.play
                    {
                        view.sync_lyric_tick(window, cx);
                    }
                    let cover_moved = next.cover != old.cover;
                    let info_moved = tags_changed
                        || next.track != old.track
                        || cover_moved
                        || next.version != old.version
                        || next.duration_ms != old.duration_ms
                        || next.format != old.format
                        || next.output_rate != old.output_rate
                        || next.transcoded != old.transcoded;
                    if info_moved {
                        view.details = overlay::Details::read(&view.ui);
                    }
                    if next.track != old.track {
                        view.scene.song.advance();
                    }
                    let lyrics_moved = view.prefs.lyrics
                        && (clock_changed || next.still_position != old.still_position || next.track != old.track);
                    let transport_moved = view.fullscreen(window)
                        && (!view.hidden || view.prefs.keep_playback)
                        && (position_changed || next.play != old.play);
                    if window.is_visible()
                        && (info_moved || lyrics_moved || transport_moved || next.status != old.status)
                    {
                        cx.notify();
                    }
                });
            }
        });
        let mut lyrics = ui.engine.slices().lyrics.clone();
        drop(lyrics.borrow_and_update());
        let lyrics_task = cx.spawn_in(window, async move |view, cx| {
            while lyrics.changed().await.is_ok() {
                let _ = view.update_in(cx, |view, window, cx| {
                    if window.is_visible() && view.prefs.lyrics {
                        view.sync_lyric_tick(window, cx);
                        cx.notify();
                    }
                });
            }
        });
        let settings = &ui.engine.slices().settings;
        follow_when(
            settings,
            cx,
            |before, after| before.autoplay() != after.autoplay(),
            |_: &mut Self, _, _| {},
        );
        follow_when(
            &ui.engine.slices().queue,
            cx,
            |old, new| (old.count == 0) != (new.count == 0),
            |_, _, _| {},
        );
        follow_when(
            &ui.engine.slices().library,
            cx,
            |old, new| (old.tracks == 0) != (new.tracks == 0),
            |_, _, _| {},
        );
        let mut view = Self {
            shell_bar: mode == Mode::Standalone
                && ui
                    .nav
                    .keep::<std::rc::Rc<std::cell::Cell<bool>>>("visualizer-shell-bar", cx)
                    .get(),
            details: overlay::Details::read(&ui),
            scene: stage::Scene::default(),
            ui,
            mode,
            panel_fullscreen: None,
            style,
            prefs,
            choosing: false,
            chooser_button: cx.focus_handle(),
            options_button: cx.focus_handle(),
            selected_choice: cx.focus_handle(),
            choices_scroll: gpui_kit::ScrollHandle::new(),
            options: None,
            seek: None,
            unsaved: false,
            hidden: false,
            dimming: false,
            last_input_ms: 0,
            timeout: None,
            lyric_tick: None,
            lyric_width: Default::default(),
            _playback: playback_task,
            _lyrics: lyrics_task,
            _keys: keys,
            _visibility: visibility,
            _bounds: bounds,
        };
        view.sync_lyric_tick(window, cx);
        view
    }

    fn sync_lyric_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lyric_tick = None;
        if !self.prefs.lyrics || !window.is_visible() {
            return;
        }
        let Some(wait) = overlay::lyric_wait(&self.ui) else {
            return;
        };
        self.lyric_tick = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(wait).await;
            let _ = view.update_in(cx, |view, window, cx| {
                if view.on_current_route(cx) && window.is_visible() {
                    cx.notify();
                    view.sync_lyric_tick(window, cx);
                }
            });
        }));
    }

    fn save(&self) {
        prefs::save(self.ui.engine.as_ref(), &self.prefs);
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let styles = Kind::ALL;
        let i = styles.iter().position(|&kind| kind == self.style).unwrap_or_default();
        let by = if forward { 1 } else { styles.len() - 1 };
        self.choose(styles[(i + by) % styles.len()], window, cx);
    }

    fn choose(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.choosing) {
            window.focus(&self.chooser_button, cx);
        }
        if kind != self.style {
            self.scene.switch(self.style, self.prefs.setup(self.style));
        }
        self.style = kind;
        self.prefs.style = self.style.name().to_owned();
        self.save();
        self.reveal(window, cx);
        cx.notify();
    }

    fn toggle_info(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.info = !self.prefs.info;
        self.save();
        self.reveal(window, cx);
        cx.notify();
    }

    fn toggle_lyrics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prefs.lyrics = !self.prefs.lyrics;
        self.save();
        self.sync_lyric_tick(window, cx);
        self.reveal(window, cx);
        cx.notify();
    }

    fn set_blurred_background(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.prefs.blurred_background == on {
            return;
        }
        self.prefs.blurred_background = on;
        self.save();
        self.reveal(window, cx);
        cx.notify();
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.timeout = None;
        self.hidden = false;
        self.dimming = false;
        if self.mode == Mode::Standalone {
            window.toggle_fullscreen();
        } else if self.fullscreen(window) {
            if self.panel_fullscreen.take() == Some(false) {
                window.toggle_fullscreen();
            }
        } else {
            let already_full = window.is_fullscreen();
            self.panel_fullscreen = Some(already_full);
            if !already_full {
                window.toggle_fullscreen();
            }
        }
        cx.notify();
    }

    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !(self.fullscreen(window) || self.prefs.watermark) || !window.is_visible() {
            return;
        }
        self.last_input_ms = self.ui.engine.mono_ms();
        if self.dimming || self.hidden {
            self.dimming = false;
            self.hidden = false;
            self.timeout = None;
            cx.notify();
        }
        if self.options.is_some() || self.choosing || self.seek.as_ref().is_some_and(|seek| seek.dragging) {
            self.hidden = false;
            self.timeout = None;
            return;
        }
        if self.timeout.is_some() {
            return;
        }
        // Mouse motion only moves the deadline. Even a high-rate mouse keeps one timer task.
        let mut last_input = self.last_input_ms;
        self.timeout = Some(cx.spawn_in(window, async move |view, cx| {
            let mut remaining = IDLE;
            let hide = loop {
                let hide = cx.background_executor().timer(remaining);
                cx.background_executor().timer(remaining.saturating_sub(FADE)).await;
                let Ok((latest, now)) = view.update_in(cx, |view, _, _| (view.last_input_ms, view.ui.engine.mono_ms()))
                else {
                    return;
                };
                if latest == last_input {
                    break hide;
                }
                last_input = latest;
                remaining = IDLE.saturating_sub(Duration::from_millis(now.saturating_sub(latest)));
            };
            let _ = view.update_in(cx, |view, window, cx| {
                if view.fullscreen(window) || view.prefs.watermark {
                    view.dimming = true;
                    cx.notify();
                }
            });
            hide.await;
            let _ = cx.update(|window, cx| {
                if !window.is_visible() {
                    return;
                }
                let hide_cursor = view.update(cx, |view, cx| {
                    let full = view.fullscreen(window);
                    if (!full && !view.prefs.watermark) || !view.on_current_route(cx) {
                        return false;
                    }
                    view.hidden = true;
                    cx.notify();
                    full
                });
                if matches!(hide_cursor, Ok(true))
                    && !window.has_focused_input(cx)
                    && cx.active_window().is_none_or(|active| active == window.window_handle())
                {
                    hide_pointer(window, cx);
                }
            });
        }));
    }
}

/// GPUI 0.3 keeps Platform::hide_cursor_until_mouse_moves private to the app. Its public
/// typing path calls that exact operation before key interception. Consume a private,
/// empty event there, without inserting text, running a binding or changing the app policy.
fn hide_pointer(window: &mut Window, cx: &mut gpui_kit::App) {
    window.dispatch_event(
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                key: HIDE_POINTER.into(),
                key_char: Some(String::new()),
                modifiers: Default::default(),
            },
            is_held: false,
            prefer_character_input: false,
        }),
        cx,
    );
}
