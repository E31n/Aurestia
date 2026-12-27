//! The visualiser fills the page, or covers the shell while the window is fullscreen.

mod chooser;
mod controls;
mod options;
mod overlay;
mod prefs;

use std::time::Duration;

use au_contracts::engine::PlayStatus;
use au_contracts::ids::{CoverId, TrackId};
use au_contracts::model::AudioFormat;
use au_contracts::nav::RouteKind;
use au_ui_kit::backdrop::{self, veil};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::Category;
use au_ui_kit::visualizer::{Kind, spectrum};
use au_ui_kit::{Registry, Tokens, UiCx};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, KeyDownEvent, Keystroke, ParentElement as _,
    PlatformInput, Point, Render, Styled as _, Subscription, Task, TestSupportExt as _, Window, anchored, canvas,
    deferred, div, point, px, size,
};

use self::options::Options;
use self::prefs::Prefs;

const IDLE: Duration = Duration::from_secs(2);
const LYRIC_TICK: Duration = Duration::from_millis(80);
const HIDE_POINTER: &str = "visualizer-hide-pointer";

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Visualizer, |route, ui, window, cx| {
        let (style, prefs) = prefs::load(&ui, route.text.as_deref());
        cx.new(|cx| Visualizer::new(ui, style, prefs, window, cx)).into()
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PlaybackKey {
    cover: Option<CoverId>,
    track: Option<TrackId>,
    format: Option<AudioFormat>,
    output_rate: Option<u32>,
    transcoded: bool,
    status: PlayStatus,
    still_position: Option<u32>,
}

impl PlaybackKey {
    fn from_slice(slice: &au_contracts::engine::PlaybackSlice) -> Self {
        Self {
            cover: slice.track.as_ref().and_then(|t| t.cover),
            track: slice.track.as_ref().map(|t| t.id),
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
    style: Kind,
    prefs: Prefs,
    choosing: bool,
    selected_choice: gpui_kit::FocusHandle,
    choices_scroll: gpui_kit::ScrollHandle,
    options: Option<Options>,
    /// A slider is still being moved.
    unsaved: bool,
    hidden: bool,
    timeout: Option<Task<()>>,
    lyric_tick: Option<Task<()>>,
    lyric_width: overlay::LyricWidth,
    _playback: Task<()>,
    _lyrics: Task<()>,
    _keys: Subscription,
    _visibility: Subscription,
}

impl Visualizer {
    fn new(ui: UiCx, style: Kind, prefs: Prefs, window: &mut Window, cx: &mut Context<Self>) -> Self {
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
            if key.modifiers.modified()
                || window.has_focused_input(cx)
                || window.has_active_dialog(cx)
                || window.has_active_sheet(cx)
            {
                return;
            }
            let handled = weak.update(cx, |view, cx| {
                if view.ui.nav.current(cx).kind != RouteKind::Visualizer {
                    return false;
                }
                // There the arrows move a slider.
                let inside = view
                    .options
                    .as_ref()
                    .is_some_and(|options| options.focus.contains_focused(window, cx));
                match key.key.as_str() {
                    "escape" if view.choosing => view.toggle_chooser(window, cx),
                    "s" => view.toggle_chooser(window, cx),
                    "escape" if view.options.is_some() => view.toggle_options(window, cx),
                    "o" => view.toggle_options(window, cx),
                    _ if inside => return false,
                    "left" => view.step(false, window, cx),
                    "right" => view.step(true, window, cx),
                    "f" => view.toggle(window, cx),
                    "i" => view.toggle_info(window, cx),
                    "l" => view.toggle_lyrics(window, cx),
                    "escape" if window.is_fullscreen() => view.toggle(window, cx),
                    _ => return false,
                }
                true
            });
            if matches!(handled, Ok(true)) {
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        let visibility = cx.observe_window_visibility(window, |view, visibility, window, cx| {
            view.timeout = None;
            view.hidden = false;
            view.sync_lyric_tick(window, cx);
            if visibility.is_visible() {
                cx.notify();
            }
        });
        // Watch track, quality and status changes without redrawing on every position tick.
        let mut playback = ui.engine.slices().playback.clone();
        let mut previous = PlaybackKey::from_slice(&playback.borrow_and_update());
        let playback_task = cx.spawn_in(window, async move |view, cx| {
            while playback.changed().await.is_ok() {
                let next = PlaybackKey::from_slice(&playback.borrow_and_update());
                if next == previous {
                    continue;
                }
                let old = previous;
                previous = next;
                let _ = view.update_in(cx, |view, window, cx| {
                    if next.status != old.status || next.track != old.track {
                        view.sync_lyric_tick(window, cx);
                    }
                    let cover_moved =
                        next.cover != old.cover && (view.style.around_art() || view.prefs.blurred_background);
                    let info_moved = view.prefs.info
                        && (next.track != old.track
                            || next.format != old.format
                            || next.output_rate != old.output_rate
                            || next.transcoded != old.transcoded);
                    let lyrics_moved =
                        view.prefs.lyrics && (next.still_position != old.still_position || next.track != old.track);
                    if window.is_visible() && (cover_moved || info_moved || lyrics_moved || next.track != old.track) {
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
        let mut view = Self {
            ui,
            style,
            prefs,
            choosing: false,
            selected_choice: cx.focus_handle(),
            choices_scroll: gpui_kit::ScrollHandle::new(),
            options: None,
            unsaved: false,
            hidden: false,
            timeout: None,
            lyric_tick: None,
            lyric_width: Default::default(),
            _playback: playback_task,
            _lyrics: lyrics_task,
            _keys: keys,
            _visibility: visibility,
        };
        view.sync_lyric_tick(window, cx);
        view
    }

    fn sync_lyric_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let playing = self.ui.engine.slices().playback.borrow().status == PlayStatus::Playing;
        let active = self.prefs.lyrics && window.is_visible() && playing && overlay::has_synced_lyrics(&self.ui);
        if !active {
            self.lyric_tick = None;
            return;
        }
        if self.lyric_tick.is_some() {
            return;
        }
        self.lyric_tick = Some(cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(LYRIC_TICK).await;
                let keep = view.update_in(cx, |view, window, cx| {
                    let playing = view.ui.engine.slices().playback.borrow().status == PlayStatus::Playing;
                    let on =
                        view.prefs.lyrics && window.is_visible() && playing && overlay::has_synced_lyrics(&view.ui);
                    if !on {
                        view.lyric_tick = None;
                        return false;
                    }
                    if view.ui.nav.current(cx).kind != RouteKind::Visualizer {
                        view.lyric_tick = None;
                        return false;
                    }
                    cx.notify();
                    true
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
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
        self.choosing = false;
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
        window.toggle_fullscreen();
        cx.notify();
    }

    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_fullscreen() || !window.is_visible() {
            return;
        }
        if self.options.is_some() || self.choosing {
            self.hidden = false;
            self.timeout = None;
            return;
        }
        if self.hidden {
            self.hidden = false;
            cx.notify();
        }
        // One cancellable deadline. A paused player does not have to keep rendering to check the clock.
        self.timeout = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(IDLE).await;
            let _ = cx.update(|window, cx| {
                if !window.is_fullscreen() || !window.is_visible() {
                    return;
                }
                let hide = view.update(cx, |view, cx| {
                    if view.ui.nav.current(cx).kind != RouteKind::Visualizer {
                        return false;
                    }
                    view.hidden = true;
                    cx.notify();
                    true
                });
                if matches!(hide, Ok(true))
                    && !window.has_focused_input(cx)
                    && cx.active_window().is_none_or(|active| active == window.window_handle())
                {
                    hide_pointer(window, cx);
                }
            });
        }));
    }
}

impl Render for Visualizer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let full = window.is_fullscreen();
        if !full {
            self.timeout = None;
            self.hidden = false;
        } else if !self.hidden && self.timeout.is_none() && self.options.is_none() && !self.choosing {
            self.reveal(window, cx);
        }
        let tokens = *Tokens::get(cx);
        let mut stage = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .occlude()
            .on_mouse_move(cx.listener(|view, _, window, cx| view.reveal(window, cx)))
            .on_any_mouse_down(cx.listener(|view, _, window, cx| view.reveal(window, cx)));
        if self.prefs.blurred_background {
            backdrop::sync(window, cx);
            stage = stage.child(
                div()
                    .id("visualizer-backdrop")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .child(veil()),
            );
        }

        // The toolbar's two groups occupy separate rows on phone-sized windows.
        let wrapped = window.viewport_size().width < px(404.0);
        let clearance = if wrapped { 42.0 } else { 0.0 };
        let lyric = if self.prefs.lyrics {
            overlay::lyric(&self.ui, full, &tokens, &mut self.lyric_width, window)
        } else {
            None
        };
        let bottom = if lyric.is_some() {
            88.0
        } else if full {
            16.0
        } else {
            70.0
        };
        let narrow = window.viewport_size().width < px(if full { 1180.0 } else { 1400.0 });
        let setup = self.prefs.setup(self.style);
        let hole = f32::from(setup.look.hole) / 100.0;
        let mut picture = div().relative().size_full().child(spectrum(
            self.style
                .with(setup.look)
                .rotate(setup.rotate && Category::Visualizer.enabled(cx)),
            setup.bars,
            f32::from(setup.gain) / 100.0,
            None,
        ));
        if self.style.around_art() {
            let playback = self.ui.engine.slices().playback.borrow();
            picture = picture.child(center_art(
                playback.track.as_ref().and_then(|t| t.cover),
                hole,
                setup.art_gap,
            ));
        }
        let info = if self.prefs.info {
            overlay::info(&self.ui, &tokens, narrow)
        } else {
            None
        };
        if info.is_some() {
            stage = stage.child(overlay::top_scrim(&tokens));
        }
        if lyric.is_some() {
            stage = stage.child(overlay::bottom_scrim(&tokens));
        }
        // Only the current line's measured rows take space from the picture.
        // Its column spans the whole stage, including both sides of a ring.
        stage = stage.child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .pt(px(if narrow && self.prefs.info {
                    88.0
                } else if self.prefs.info {
                    96.0
                } else if full {
                    16.0
                } else {
                    70.0
                }))
                .pb(px(bottom + clearance))
                .child(div().w_full().flex_1().min_h_0().px(px(24.0)).child(picture))
                .children(lyric),
        );
        if let Some(info) = info {
            stage = stage.child(info);
        }

        if self.ui.engine.slices().playback.borrow().track.is_none() {
            stage = stage.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(tokens.ink_muted)
                    .child(gpui_kit::text!(au_ui_kit::t!("now_playing.empty-title"))),
            );
        }
        if !self.hidden {
            // Both panels shrink and scroll above the controls, even when the
            // controls wrap or the player shares the viewport with a sidebar.
            stage = stage.child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .left_0()
                    .right_0()
                    .mx_auto()
                    .w(px(420.0))
                    .max_w(gpui_kit::relative(0.96))
                    .max_h(gpui_kit::relative(0.94))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .items_center()
                    .on_mouse_down_out(cx.listener(|view, _, window, cx| {
                        if view.choosing {
                            view.toggle_chooser(window, cx);
                        }
                    }))
                    .children(self.chooser(cx))
                    .children(self.options_panel(window, cx))
                    .child(self.controls(full, cx)),
            );
        }
        if full {
            let viewport = window.viewport_size();
            // Draw over the rail and player bar without changing the layout of the shell beneath.
            deferred(
                anchored()
                    .position(Point::default())
                    .child(stage.w(viewport.width).h(viewport.height)),
            )
            .into_any_element()
        } else {
            stage.into_any_element()
        }
    }
}

/// The page can be much narrower than the window. Fit the round disc inside the ring and keep the chosen gap
/// between the disc edge and the inner start of the bars at every bass level.
fn center_art(id: Option<CoverId>, hole: f32, art_gap: u16) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let bass = if !Category::Visualizer.enabled(cx) {
                0.0
            } else {
                au_ui_kit::visualizer::bass(cx)
            };
            let bar_r = bounds.size.width.min(bounds.size.height) * (0.24 + bass * 0.03) * hole;
            let share = 0.96 - 0.40 * (f32::from(art_gap.min(100)) / 100.0);
            let side = bar_r * 2.0 * share;
            let center = bounds.center();
            let origin = point(center.x - side * 0.5, center.y - side * 0.5);
            let mut art = cover(id, side).round(side * 0.5).into_any_element();
            let _ = art.prepaint_as_root(origin, size(side, side).into(), window, cx);
            art
        },
        |_, mut art, window, cx| art.paint(window, cx),
    )
    .absolute()
    .inset_0()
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
