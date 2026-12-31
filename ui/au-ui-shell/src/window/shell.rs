//! The frame around every page: title bar, rail, page and player bar.

use std::time::Duration;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, ThemeIntent};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::{self, FrostLevel, frosted, veil};
use au_ui_kit::controls::{IconSized as _, Selectable, icon_button, navigation_button};
use au_ui_kit::motion::{Category, Preferences, Preset, spring_with_travel};
use au_ui_kit::{Registry, Tokens, UiCx, follow, set_theme, set_theme_paused, top_field};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext, ClickEvent, Context, Div, Entity, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, NavigationDirection, ParentElement, Render, Styled, Subscription, Task, TestSupportExt as _,
    Window, WindowAppearance, WindowOptions, div, px,
};

use super::frame::{self, Wide};
use super::notices::{self, Toasts};
use super::place::{WindowPlace, window_options};
use super::rail::{self, Shelf};
use super::requests;
use super::title_bar;
use crate::nav::{self, PageMotion, Trail};
use crate::palette;
use crate::player_bar::{PlacementChanged, PlayerBar};

const FRAME_MARGIN: f32 = 8.;

/// The window frame. What is inside comes only from the [`Registry`] it is given.
pub struct Shell {
    pub(super) ui: UiCx,
    registry: Option<Registry>,
    page: Option<AnyView>,
    shown_route: Option<Route>,
    page_motion: PageMotion,
    player_bar: Option<Entity<PlayerBar>>,
    trail: Trail,
    pub(super) toasts: Toasts,
    started: bool,
    _history: Option<Subscription>,
    _bounds: Option<Subscription>,
    _visibility: Option<Subscription>,
    _appearance: Option<Subscription>,
    /// What the engine was told last.
    dark: Option<bool>,
    _keys: Option<Subscription>,
    _escape: Option<Subscription>,
    _rail: Option<Subscription>,
    /// What was chosen in the palette lately.
    pub(super) recent: palette::Recent,
    shelf: Option<Entity<Shelf>>,
    _loops: Vec<Task<()>>,
    _save: Option<Task<()>>,
    pending_place: Option<serde_json::Value>,
    placed: Option<WindowPlace>,
}

impl Shell {
    pub fn new(cx: UiCx, reg: Registry) -> Self {
        Self {
            ui: cx,
            registry: Some(reg),
            page: None,
            shown_route: None,
            page_motion: PageMotion::default(),
            player_bar: None,
            trail: Trail::default(),
            toasts: Toasts::default(),
            started: false,
            _history: None,
            _bounds: None,
            _visibility: None,
            _appearance: None,
            dark: None,
            _keys: None,
            _escape: None,
            _rail: None,
            recent: palette::Recent::default(),
            shelf: None,
            _loops: Vec::new(),
            _save: None,
            pending_place: None,
            placed: None,
        }
    }

    /// The options a window of this app opens with. Remembered bounds live under `ui.window`.
    pub fn window_options(ui: &UiCx, cx: &App) -> WindowOptions {
        window_options(ui, cx)
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.started {
            return;
        }
        self.started = true;
        if let Some(registry) = self.registry.take() {
            registry.install(cx);
        }
        crate::settings::fonts::watch(&self.ui, cx);
        crate::settings::updates::watch_settings(&self.ui, cx);
        let settings = &self.ui.engine.slices().settings;
        cx.set_global(Wide(frame::saved_expansion(&settings.borrow())));
        au_ui_kit::follow_when(
            settings,
            cx,
            |before, after| frame::saved_expansion(before) != frame::saved_expansion(after),
            |_: &mut Self, settings, cx| cx.set_global(Wide(frame::saved_expansion(&settings))),
        );
        au_ui_kit::follow_when(
            settings,
            cx,
            |before, after| Preferences::from(before) != Preferences::from(after),
            |_: &mut Self, settings, cx| Preferences::from(settings.as_ref()).apply(cx),
        );
        Preferences::from(settings.borrow().as_ref()).apply(cx);
        au_ui_kit::follow_when(
            settings,
            cx,
            |before, after| backdrop::blur_percent(before) != backdrop::blur_percent(after),
            |_: &mut Self, settings, cx| backdrop::set_blur(backdrop::blur_percent(&settings), cx),
        );
        backdrop::set_blur(backdrop::blur_percent(&settings.borrow()), cx);
        au_ui_kit::follow_when(
            settings,
            cx,
            |before, after| au_ui_kit::cover::keep_in_memory(before) != au_ui_kit::cover::keep_in_memory(after),
            |_: &mut Self, settings, cx| {
                au_ui_kit::cover::set_memory_cache(au_ui_kit::cover::keep_in_memory(&settings), cx)
            },
        );
        au_ui_kit::cover::set_memory_cache(au_ui_kit::cover::keep_in_memory(&settings.borrow()), cx);
        au_ui_kit::follow_when(
            settings,
            cx,
            |before, after| Tokens::preferred_style(before) != Tokens::preferred_style(after),
            |_: &mut Self, settings, cx| Tokens::set_color_style(Tokens::preferred_style(&settings), cx),
        );
        Tokens::set_color_style(Tokens::preferred_style(&settings.borrow()), cx);
        let gradient = |settings: &au_contracts::engine::SettingsSlice| {
            settings.ui::<bool>(au_ui_kit::GRADIENT_SETTING).unwrap_or(false)
        };
        au_ui_kit::follow_when(
            settings,
            cx,
            move |before, after| gradient(before) != gradient(after),
            move |_: &mut Self, settings, cx| au_ui_kit::set_gradient(gradient(&settings), cx),
        );
        au_ui_kit::set_gradient(gradient(&settings.borrow()), cx);
        // A cached palette can stay unchanged when a prefetch becomes audible.
        // Give failed artwork a chance to recover even on pages without a player.
        au_ui_kit::follow_when(
            &self.ui.engine.slices().playback,
            cx,
            |old, next| {
                next.status == au_contracts::engine::PlayStatus::Playing
                    && (old.play != next.play || old.status != next.status)
            },
            |_: &mut Self, _, _| {},
        );
        // Apply a restored theme even when idle, but skip the initial transparent placeholder.
        let theme = self.ui.engine.slices().theme.borrow().clone();
        if theme.tokens.background.0 & 0xff != 0 || theme.reduce_motion || theme.backdrop.is_some() {
            set_theme(&theme, cx);
        }
        follow(&self.ui.engine.slices().theme, cx, |_: &mut Self, theme, cx| {
            set_theme(&theme, cx);
        });
        self._history = Some(cx.observe(self.ui.nav.history(), |shell, _, cx| {
            shell.trail.moved();
            cx.notify();
        }));
        cx.on_release(|shell, _| shell.save_place()).detach();
        self._bounds = Some(cx.observe_window_bounds(window, |shell, window, cx| {
            shell.place_changed(window, cx);
        }));
        self._visibility = Some(cx.observe_window_visibility(window, |shell, visibility, window, cx| {
            let hidden = !visibility.is_visible();
            set_theme_paused(hidden, cx);
            if hidden {
                shell.player_bar = None;
                shell.shelf = None;
                backdrop::release(window, cx);
                // Hidden windows receive no further platform frames. Replace the
                // last painted tree once, without presenting it, after the other
                // visibility observers have released their resources.
                window.defer(cx, |window, cx| {
                    if !window.is_visible() {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        window.defer(cx, |window, cx| {
                            if !window.is_visible() {
                                au_ui_kit::trim_idle_images(cx);
                            }
                        });
                    }
                });
            } else {
                // Rebuild the suspended route even if no engine slice changed.
                window.refresh();
            }
            cx.notify();
        }));
        set_theme_paused(!window.is_visible(), cx);
        self._appearance = Some(cx.observe_window_appearance(window, |shell, window, _cx| {
            shell.tell_appearance(window);
        }));
        self.tell_appearance(window);
        self._rail = Some(cx.observe_global::<Wide>(|_, cx| cx.notify()));
        self.watch_keys(window, cx);
        self._loops.push(notices::run(self.ui.engine.clone(), window, cx));
        self._loops.push(requests::run(self.ui.engine.clone(), window, cx));
    }

    fn tell_appearance(&mut self, window: &Window) {
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        if self.dark.replace(dark) != Some(dark) {
            self.ui
                .engine
                .dispatch(Intent::Theme(ThemeIntent::SystemLooks { dark }));
        }
    }

    fn watch_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let ui = self.ui.clone();
        let recent = self.recent.clone();
        // Only unhandled Escape reaches this observer. A focused widget, dropdown,
        // embedded panel or fullscreen view gets the first chance to close.
        let back = weak.clone();
        self._escape = Some(App::observe_keystrokes(cx, move |event, window, cx| {
            if window.window_handle() != handle
                || event.keystroke.key != "escape"
                || event.keystroke.modifiers.modified()
                || event.action.is_some()
                || window.default_prevented()
                || window.has_active_dialog(cx)
                || window.has_active_sheet(cx)
                || au_ui_kit::player_keys::in_popup(event)
            {
                return;
            }
            let _ = back.update(cx, |shell, cx| {
                let kind = shell.ui.nav.current(cx).kind;
                if nav::RAIL.iter().any(|(tab, _)| *tab == kind)
                    || matches!(
                        kind,
                        RouteKind::Onboarding | RouteKind::WidgetBuilder | RouteKind::Customise
                    )
                {
                    return;
                }
                if !shell.go_back(cx) {
                    shell.ui.nav.go(nav::route(RouteKind::Home), cx);
                }
                window.prevent_default();
                cx.stop_propagation();
            });
        }));
        self._keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle
                || window.has_active_dialog(cx)
                || window.has_active_sheet(cx)
                || au_ui_kit::player_keys::in_popup(event)
                || window.default_prevented()
                || (event.keystroke.key == "escape" && !event.keystroke.modifiers.modified())
            {
                return;
            }
            let stroke = &event.keystroke;
            if crate::keymap::handle(event, &ui, &recent, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            let alt = stroke.modifiers.alt
                && !stroke.modifiers.control
                && !stroke.modifiers.shift
                && !stroke.modifiers.platform;
            if alt && (stroke.key == "left" || stroke.key == "right") {
                let back = stroke.key == "left";
                let moved = weak.update(
                    cx,
                    |shell, cx| if back { shell.go_back(cx) } else { shell.go_forward(cx) },
                );
                if matches!(moved, Ok(true)) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }
        }));
    }

    pub(super) fn go_back(&mut self, cx: &mut App) -> bool {
        let ui = self.ui.clone();
        self.trail.back(&ui, cx)
    }

    pub(super) fn go_forward(&mut self, cx: &mut App) -> bool {
        let ui = self.ui.clone();
        self.trail.forward(&ui, cx)
    }

    pub(super) fn can_go_forward(&self) -> bool {
        self.trail.can_go_forward()
    }

    fn place_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = WindowPlace::of(window, cx) else {
            return;
        };
        if self.placed.as_ref() == Some(&place) {
            return;
        }
        let value = match serde_json::to_value(&place) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(%error, "the window place cannot be saved");
                return;
            }
        };
        self.placed = Some(place);
        self.pending_place = Some(value);
        self._save = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            let _ = shell.update(cx, |shell, _| shell.save_place());
        }));
    }

    fn save_place(&mut self) {
        if let Some(value) = self.pending_place.take() {
            self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui("window".into()),
                value,
            }));
        }
    }

    /// The strip keeps its full layout as the space above the bottom edge opens and closes.
    fn playback_strip(
        &mut self,
        visible: bool,
        phone: bool,
        frame_width: f32,
        travel: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Div>, f32) {
        let shown = spring_with_travel(
            "shell-player-strip",
            if visible { 1.0_f32 } else { 0.0 },
            Preset::Snappy,
            travel && Category::Player.enabled(cx),
            window,
            cx,
        )
        .clamp(0., 1.);
        if shown <= 0.001 {
            if !visible {
                self.player_bar = None;
            }
            return (None, 0.);
        }
        let bar = self.player_bar.get_or_insert_with(|| {
            let ui = self.ui.clone();
            let bar = cx.new(|cx| PlayerBar::new(ui, frame_width, cx));
            cx.subscribe(&bar, |_, _, _: &PlacementChanged, cx| cx.notify())
                .detach();
            bar
        });
        bar.update(cx, |bar, cx| bar.set_frame_width(frame_width, cx));
        let inset = bar.read(cx).inset(phone);
        let height = (bar.read(cx).height(phone, window) + 2. * inset) * shown;
        let mut slot = div().relative().w_full().flex_shrink_0();
        slot = if inset > 0. {
            slot.child(div().w_full().p(px(inset)).child(bar.clone()))
        } else {
            slot.child(bar.clone())
        };
        if shown < 1. {
            slot = slot.h(px(height)).overflow_hidden().opacity(shown);
        }
        if !visible {
            // A press during dismissal must not activate a control sliding under the pointer.
            slot = slot.child(div().absolute().inset_0().occlude());
        }
        (Some(slot), if inset > 0. { height } else { 0. })
    }

    fn bottom_nav(
        &self,
        route: &Route,
        frosted_frame: bool,
        tokens: &Tokens,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let edge = tokens.border;
        // Keep every destination reachable with a touch target of at least 40 px.
        let (rows, height, max_target) = if width < 40.0 * nav::RAIL.len() as f32 {
            (2, 96.0, 44.0)
        } else {
            (1, 56.0, 48.0)
        };
        let columns = nav::RAIL.len().div_ceil(rows);
        let mut bar = div()
            .id("shell-bottom-nav")
            .test_support()
            .relative()
            .grid()
            .grid_cols(columns as u16)
            .grid_rows(rows as u16)
            .flex_shrink_0()
            .overflow_hidden()
            .items_center()
            .w_full()
            .h(px(height))
            .border_t_1()
            .border_color(edge);
        if frosted_frame {
            bar = bar.child(frosted(FrostLevel::Sheet));
        } else {
            bar = bar.bg(tokens.surface);
        }
        let target = px((width / columns as f32).min(max_target));
        for (index, (kind, icon)) in nav::RAIL.into_iter().enumerate() {
            let selected = nav::rail_place(route.kind) == kind;
            let label = nav::title(kind);
            let fg = if selected {
                tokens.accent_soft_ink
            } else {
                tokens.ink_muted
            };
            let item = icon_button(("shell-nav-bottom", index), icon, label)
                .sized(target, px(20.0))
                .rounded(px(999.0))
                .text_color(fg)
                .selected(selected)
                .aria_selected(selected)
                .on_click(cx.listener(move |shell: &mut Shell, _: &ClickEvent, _, cx| {
                    shell.ui.nav.go(nav::route(kind), cx);
                }));
            let item = navigation_button(("bottom-highlight", index), item, selected, tokens);
            bar = bar.child(div().flex().justify_center().child(item));
        }
        bar
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.start(window, cx);
        if !window.is_visible() {
            return div().size_full();
        }
        backdrop::sync(window, cx);
        let tokens = *Tokens::get(cx);
        let route = self.ui.nav.current(cx);
        let width = f32::from(window.viewport_size().width);
        let phone = width < 720.0;
        top_field::host(!phone, cx);
        if self.shown_route.as_ref() != Some(&route) || self.page.is_none() {
            self.page_motion.visit(self.shown_route.as_ref(), &route, &self.ui, cx);
            // A non-floating strip takes layout space and has zero player_inset.
            // Tell the visualizer it shares the page with a strip in either style.
            if route.kind == RouteKind::Visualizer {
                self.ui
                    .nav
                    .keep::<std::rc::Rc<std::cell::Cell<bool>>>("visualizer-shell-bar", cx)
                    .set(true);
            }
            let page = Registry::open(route.clone(), &self.ui, window, cx);
            self.page = Some(page);
            self.shown_route = Some(route.clone());
        }
        let immersive = matches!(route.kind, RouteKind::Player | RouteKind::Home);
        let frosted_frame = phone && immersive;
        let page = self.page.clone();
        let shell = cx.weak_entity();
        let mut root = div()
            .relative()
            .size_full()
            .text_base()
            .flex()
            .flex_col()
            .text_color(tokens.ink)
            // Deferred fullscreen content occludes the shell's hitbox. Window
            // capture still receives the two dedicated mouse navigation buttons.
            .child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |_, (), window, _| {
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if !phase.capture() || window.has_active_dialog(cx) || window.has_active_sheet(cx) {
                                return;
                            }
                            let MouseButton::Navigate(direction) = event.button else {
                                return;
                            };
                            let _ = shell.update(cx, |shell, cx| match direction {
                                NavigationDirection::Back => shell.go_back(cx),
                                NavigationDirection::Forward => shell.go_forward(cx),
                            });
                            cx.stop_propagation();
                        });
                    },
                )
                .absolute()
                .inset_0(),
            );
        // A fullscreen visualizer paints its own viewport. Don't also paint the
        // shelf, title bar and a second transport under its opaque backdrop.
        if route.kind == RouteKind::Visualizer && window.is_fullscreen() {
            self.ui.nav.set_player_inset(px(0.), cx);
            self.player_bar = None;
            self.shelf = None;
            return root.children(page);
        }
        let wide = width >= 1100.0 && frame::wide(cx);
        let target: f32 = if wide { 220.0 } else { 56.0 };
        let still = !Category::Navigation.enabled(cx) || self.ui.engine.slices().theme.borrow().reduce_motion;
        let frame_width = if phone { width } else { width - target - FRAME_MARGIN };
        let (mut bar, floating_height) = self.playback_strip(!immersive, phone, frame_width, !still, window, cx);
        let overlay = floating_height > 0. && matches!(route.kind, RouteKind::Lyrics | RouteKind::Visualizer);
        self.ui
            .nav
            .set_player_inset(px(if overlay { floating_height } else { 0. }), cx);
        let rail_width = spring_with_travel(
            "shell-rail-width",
            target,
            Preset::Snappy,
            !still && width >= 1100.0,
            window,
            cx,
        )
        .clamp(56.0, 220.0);
        let top = title_bar::draw(self, &route, frosted_frame, (!phone).then_some(wide), window, cx);

        let mut page_area = div().flex_1().min_h_0().min_w_0().relative().overflow_hidden();
        if let Some(page) = page {
            let (x, y, opacity) = self.page_motion.sample(!still, window, cx);
            page_area = page_area.child(
                div()
                    .relative()
                    .size_full()
                    .left(px(x))
                    .top(px(y))
                    .opacity(opacity)
                    .child(page),
            );
        }

        // Keep the entire backdrop in one coordinate system. Only the content
        // inside these pages reserves the strip, so its margins show the artwork.
        if overlay && let Some(strip) = bar.take() {
            page_area = page_area.child(strip.absolute().bottom_0().left_0().right_0());
        }
        root = root.bg(if phone { tokens.background } else { tokens.surface });
        if frosted_frame {
            root = root.child(veil());
        }
        root = root.child(top);

        if phone {
            root = root.child(page_area);
            if let Some(bar) = bar {
                root = root.child(bar);
            }
            root = root.child(self.bottom_nav(&route, frosted_frame, &tokens, width, cx));
        } else {
            // Reserve the strip's space in the frame so the page can scroll its last row fully into view.
            if self.player_bar.as_ref().is_some_and(|bar| bar.read(cx).floating())
                && let Some(strip) = bar.take()
            {
                page_area = div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(page_area)
                    .child(strip);
            }
            // A shared frame surrounds the content, including pages that paint
            // edge-to-edge artwork. Popovers are deferred above these corners.
            page_area = page_area
                .mr(px(FRAME_MARGIN))
                .mb(px(if bar.is_some() { 0. } else { FRAME_MARGIN }))
                .bg(tokens.background)
                .child(frame_corners(tokens.surface));
            let shelf = self
                .shelf
                .get_or_insert_with(|| {
                    let ui = self.ui.clone();
                    cx.new(|cx| Shelf::new(ui, cx))
                })
                .clone();
            // The page has its new size at once and is laid out once, not again for every step of the rail. An opening
            // rail covers its place from the start, a closing one lies over the page until it is gone.
            let closes = rail_width > target + 0.5;
            let panel = rail_width.max(target);
            let reveal = rail::label_opacity(rail_width);
            if shelf.read(cx).reveal != reveal {
                shelf.update(cx, |shelf, cx| {
                    shelf.reveal = reveal;
                    cx.notify();
                });
            }
            let rail = rail::draw(&self.ui, shelf, &route, panel, rail_width, frosted_frame, &tokens);
            let body = div().relative().flex().flex_1().min_h_0().w_full();
            root = root.child(if closes {
                body.child(page_area.ml(px(target)))
                    .child(div().absolute().left_0().top_0().bottom_0().occlude().child(rail))
            } else {
                body.child(rail).child(page_area)
            });
            if let Some(bar) = bar {
                root = root.child(bar);
            }
        }
        root
    }
}

// GPUI content masks are rectangular. Cover just the outside of each arc
// without adding a second full-size texture or intercepting pointer events.
fn frame_corners(color: gpui_kit::Hsla) -> impl IntoElement {
    use gpui_kit::{PathBuilder, canvas, point};
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let r = 18_f32
                .min(bounds.size.width.as_f32() * 0.5)
                .min(bounds.size.height.as_f32() * 0.5);
            if r <= 0. {
                return;
            }
            for (x, dx) in [(bounds.left(), 1.), (bounds.right(), -1.)] {
                for (y, dy) in [(bounds.top(), 1.), (bounds.bottom(), -1.)] {
                    let mut cut = PathBuilder::fill();
                    cut.move_to(point(x, y));
                    for i in 0..=12 {
                        let (sin, cos) = (std::f32::consts::FRAC_PI_2 * i as f32 / 12.).sin_cos();
                        cut.line_to(point(x + px(dx * r * (1. - cos)), y + px(dy * r * (1. - sin))));
                    }
                    cut.close();
                    if let Ok(path) = cut.build() {
                        window.paint_path(path, color);
                    }
                }
            }
        },
    )
    .absolute()
    .inset_0()
}
