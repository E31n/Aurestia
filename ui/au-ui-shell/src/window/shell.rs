//! The frame around every page: title bar, rail, page and player bar.

use std::time::Duration;

use au_contracts::engine::{Intent, PlaybackIntent, SettingKey, SettingsIntent};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants, Disableable, Selectable, Sizable, icon_button};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, set_theme, t};
#[cfg(not(target_os = "macos"))]
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, WindowExt as _};
use gpui_kit::{
    AnyView, App, AppContext, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, NavigationDirection, ParentElement, Render, Styled, Subscription, Task,
    TestSupportExt as _, Window, WindowOptions, div, px, text,
};

use super::notices::{self, Toasts};
use super::place::{WindowPlace, window_options};
use super::requests;
use crate::nav::{self, Trail};
use crate::player_bar::PlayerBar;

/// The window frame. What is inside comes only from the [`Registry`] it is given.
pub struct Shell {
    pub(super) ui: UiCx,
    registry: Option<Registry>,
    page: Option<AnyView>,
    shown_route: Option<Route>,
    player_bar: Option<Entity<PlayerBar>>,
    trail: Trail,
    pub(super) toasts: Toasts,
    started: bool,
    _history: Option<Subscription>,
    _bounds: Option<Subscription>,
    _keys: Option<Subscription>,
    _loops: Vec<Task<()>>,
    _save: Option<Task<()>>,
    placed: Option<WindowPlace>,
}

impl Shell {
    pub fn new(cx: UiCx, reg: Registry) -> Self {
        Self {
            ui: cx,
            registry: Some(reg),
            page: None,
            shown_route: None,
            player_bar: None,
            trail: Trail::default(),
            toasts: Toasts::default(),
            started: false,
            _history: None,
            _bounds: None,
            _keys: None,
            _loops: Vec::new(),
            _save: None,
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
        follow(&self.ui.engine.slices().theme, cx, |_: &mut Self, theme, cx| {
            set_theme(&theme, cx);
        });
        self._history = Some(cx.observe(self.ui.nav.history(), |shell, _, cx| {
            shell.trail.moved();
            cx.notify();
        }));
        self._bounds = Some(cx.observe_window_bounds(window, |shell, window, cx| {
            shell.place_changed(window, cx);
        }));
        self.watch_keys(window, cx);
        self._loops.push(notices::run(self.ui.engine.clone(), window, cx));
        self._loops.push(requests::run(self.ui.engine.clone(), window, cx));
    }

    fn watch_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let engine = self.ui.engine.clone();
        self._keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let stroke = &event.keystroke;
            let space = stroke.key == "space" || stroke.key == " " || stroke.key_char.as_deref() == Some(" ");
            if space && !stroke.modifiers.modified() {
                if window.has_focused_input(cx) {
                    return;
                }
                engine.dispatch(Intent::Playback(PlaybackIntent::Toggle));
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
        let engine = self.ui.engine.clone();
        self._save = Some(cx.spawn(async move |shell, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            if shell.update(cx, |_, _| {}).is_err() {
                return;
            }
            engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui("window".into()),
                value,
            }));
        }));
    }

    fn top_bar(&self, route: &Route, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let back = icon_button("shell-back", IconName::ArrowLeft, t!("shell.back"))
            .disabled(!self.ui.nav.can_go_back(cx))
            .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
                shell.go_back(cx);
            }));
        let heading = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(14.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text!(nav::title(route.kind)));
        let search = icon_button("shell-search", IconName::Search, t!("shell.nav-search")).on_click(cx.listener(
            |shell, _: &ClickEvent, _, cx| {
                shell.ui.nav.go(nav::route(RouteKind::Search), cx);
            },
        ));
        #[cfg(not(target_os = "macos"))]
        {
            div()
                .id("shell-top-bar")
                .test_support()
                .flex_shrink_0()
                .bg(tokens.background)
                .child(TitleBar::new().h(px(48.0)).child(back).child(heading).child(search))
        }
        #[cfg(target_os = "macos")]
        {
            div()
                .id("shell-top-bar")
                .test_support()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .h(px(48.0))
                .px_3()
                .bg(tokens.background)
                .border_b_1()
                .border_color(tokens.border)
                .child(back)
                .child(heading)
                .child(search)
        }
    }

    fn rail(
        &self,
        route: &Route,
        icons_only: bool,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let width = if icons_only { px(56.0) } else { px(220.0) };
        let mut rail = div()
            .id("shell-rail")
            .test_support()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(width)
            .h_full()
            .items_center()
            .gap_1()
            .px_2()
            .py_2()
            .bg(tokens.surface)
            .border_r_1()
            .border_color(tokens.border);
        for (index, (kind, icon)) in nav::RAIL.into_iter().enumerate() {
            let selected = nav::rail_place(route.kind) == kind;
            let label = nav::rail_label(kind);
            let click = cx.listener(move |shell: &mut Shell, _: &ClickEvent, _, cx| {
                shell.ui.nav.go(nav::route(kind), cx);
            });
            let item = if icons_only {
                icon_button(("shell-nav", index), icon, label)
                    .selected(selected)
                    .aria_selected(selected)
                    .on_click(click)
                    .into_any_element()
            } else {
                // A label of its own would be centred, and the icons would not stand in one line.
                let content = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_1()
                    .child(Icon::new(icon).with_size(px(18.0)))
                    .child(div().text_size(px(14.0)).child(label.clone()));
                Button::new(("shell-nav", index))
                    .ghost()
                    .accessibility_label(label)
                    .child(content)
                    .selected(selected)
                    .aria_selected(selected)
                    .w_full()
                    .h(px(36.0))
                    .on_click(click)
                    .into_any_element()
            };
            rail = rail.child(item);
        }
        rail
    }

    fn bottom_nav(&self, route: &Route, tokens: &Tokens, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut bar = div()
            .id("shell-bottom-nav")
            .test_support()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_around()
            .w_full()
            .h(px(56.0))
            .px_2()
            .bg(tokens.surface)
            .border_t_1()
            .border_color(tokens.border);
        for (index, (kind, icon)) in nav::RAIL.into_iter().enumerate() {
            let selected = nav::rail_place(route.kind) == kind;
            let label = nav::rail_label(kind);
            let item = icon_button(("shell-nav-bottom", index), icon, label)
                .selected(selected)
                .aria_selected(selected)
                .on_click(cx.listener(move |shell: &mut Shell, _: &ClickEvent, _, cx| {
                    shell.ui.nav.go(nav::route(kind), cx);
                }));
            bar = bar.child(div().flex().flex_1().justify_center().child(item));
        }
        bar
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.start(window, cx);
        let tokens = *Tokens::get(cx);
        let route = self.ui.nav.current(cx);
        if self.shown_route.as_ref() != Some(&route) || self.page.is_none() {
            let page = Registry::open(route.clone(), &self.ui, window, cx);
            self.page = Some(page);
            self.shown_route = Some(route.clone());
        }
        let shows_bar = !matches!(route.kind, RouteKind::Home | RouteKind::Player);
        if !shows_bar {
            self.player_bar = None;
        } else if self.player_bar.is_none() {
            let ui = self.ui.clone();
            self.player_bar = Some(cx.new(|cx| PlayerBar::new(ui, cx)));
        }
        let bar = self.player_bar.clone();
        let page = self.page.clone();
        let top = self.top_bar(&route, &tokens, cx);
        let width = f32::from(window.viewport_size().width);
        let phone = width < 720.0;
        let icons_only = width < 1100.0;

        let mut page_area = div().flex_1().min_h_0().min_w_0().relative();
        if let Some(page) = page {
            page_area = page_area.child(page);
        }

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(top)
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|shell, _: &MouseDownEvent, _, cx| {
                    shell.go_back(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|shell, _: &MouseDownEvent, _, cx| {
                    shell.go_forward(cx);
                }),
            );

        if phone {
            root = root.child(page_area);
            if let Some(bar) = bar {
                root = root.child(bar);
            }
            root = root.child(self.bottom_nav(&route, &tokens, cx));
        } else {
            let body = div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(self.rail(&route, icons_only, &tokens, cx))
                .child(page_area);
            root = root.child(body);
            if let Some(bar) = bar {
                root = root.child(bar);
            }
        }
        root
    }
}
