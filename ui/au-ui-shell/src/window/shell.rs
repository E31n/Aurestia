//! The frame around every page: title bar, rail, page and player bar.

use std::time::Duration;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, ThemeIntent};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::{self, FrostLevel, frosted, veil};
use au_ui_kit::controls::{ButtonVariants, Disableable, Selectable, Sizable, icon_button};
use au_ui_kit::motion::{Preset, spring};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, set_theme, set_theme_paused, t};
#[cfg(not(target_os = "macos"))]
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, WindowExt as _};
use gpui_kit::{
    AnyView, App, AppContext, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, NavigationDirection, ParentElement, Render, Styled, Subscription, Task,
    TestSupportExt as _, Window, WindowAppearance, WindowOptions, div, px, text,
};

use super::frame::{self, Wide};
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
    _visibility: Option<Subscription>,
    _appearance: Option<Subscription>,
    /// What the engine was told last.
    dark: Option<bool>,
    _keys: Option<Subscription>,
    _rail: Option<Subscription>,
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
            _visibility: None,
            _appearance: None,
            dark: None,
            _keys: None,
            _rail: None,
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
        self._visibility = Some(cx.observe_window_visibility(window, |_, visibility, _window, cx| {
            set_theme_paused(!visibility.is_visible(), cx);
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
        let recent = crate::palette::Recent::default();
        self._keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle || window.has_active_dialog(cx) {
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

    fn top_bar(
        &self,
        route: &Route,
        frosted_frame: bool,
        wide: Option<bool>,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rail = wide.map(|wide| {
            let label = if wide {
                t!("shell.sidebar-close")
            } else {
                t!("shell.sidebar-open")
            };
            icon_button("shell-sidebar", IconName::Sidebar, label)
                .aria_expanded(wide)
                .on_click(|_, _, cx| frame::toggle(cx))
        });
        let back = icon_button("shell-back", IconName::ArrowLeft, t!("shell.back"))
            .disabled(!self.ui.nav.can_go_back(cx))
            .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
                shell.go_back(cx);
            }));
        let heading = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(15.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text!(nav::title(route.kind)));
        let search = icon_button("shell-search", IconName::Search, t!("shell.nav-search")).on_click(cx.listener(
            |shell, _: &ClickEvent, _, cx| {
                shell.ui.nav.go(nav::route(RouteKind::Search), cx);
            },
        ));
        let edge = if frosted_frame {
            tokens.sheet_edge
        } else {
            tokens.border
        };
        #[cfg(not(target_os = "macos"))]
        {
            let mut bar = div()
                .id("shell-top-bar")
                .test_support()
                .relative()
                .flex_shrink_0()
                .overflow_hidden();
            let title_bar = TitleBar::new()
                .h(px(48.0))
                .border_color(edge)
                .children(rail)
                .child(back)
                .child(heading)
                .child(search);
            if frosted_frame {
                bar = bar
                    .child(frosted(FrostLevel::Sheet))
                    .child(title_bar.bg(tokens.background.opacity(0.0)));
            } else {
                bar = bar.bg(tokens.background).child(title_bar);
            }
            bar
        }
        #[cfg(target_os = "macos")]
        {
            let mut bar = div()
                .id("shell-top-bar")
                .test_support()
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .h(px(48.0))
                .px_3()
                .overflow_hidden()
                .border_b_1()
                .border_color(edge);
            if frosted_frame {
                bar = bar.child(frosted(FrostLevel::Sheet));
            } else {
                bar = bar.bg(tokens.background);
            }
            bar.children(rail).child(back).child(heading).child(search)
        }
    }

    fn rail(
        &self,
        route: &Route,
        width: f32,
        frosted_frame: bool,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // While it opens the words come when there is room for them.
        let icons_only = width < 150.0;
        let edge = if frosted_frame {
            tokens.sheet_edge
        } else {
            tokens.border
        };
        let mut rail = div()
            .id("shell-rail")
            .test_support()
            .relative()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .overflow_hidden()
            .w(px(width))
            .h_full()
            .items_center()
            .gap_1()
            .px_2()
            .py_3()
            .border_r_1()
            .border_color(edge);
        if frosted_frame {
            rail = rail.child(frosted(FrostLevel::Sheet));
        } else {
            rail = rail.bg(tokens.surface);
        }
        let mut brand = div()
            .w_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(10.0))
            .pt(px(4.0))
            .pb(px(14.0))
            .child(
                Icon::new(IconName::AurestiaStar)
                    .with_size(px(28.0))
                    .text_color(super::mark(tokens))
                    .flex_shrink_0(),
            );
        brand = if icons_only {
            brand.justify_center()
        } else {
            brand.px(px(10.0)).child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.ink)
                    .child(text!(t!("shell.app-title"))),
            )
        };
        rail = rail.child(brand);
        for (index, (kind, icon)) in nav::RAIL.into_iter().enumerate() {
            let selected = nav::rail_place(route.kind) == kind;
            let label = nav::rail_label(kind);
            let click = cx.listener(move |shell: &mut Shell, _: &ClickEvent, _, cx| {
                shell.ui.nav.go(nav::route(kind), cx);
            });
            let fg = if selected {
                tokens.accent_soft_ink
            } else {
                tokens.ink_muted
            };
            let item = if icons_only {
                let mut btn = icon_button(("shell-nav", index), icon, label)
                    .rounded(px(999.0))
                    .text_color(fg)
                    .selected(selected)
                    .aria_selected(selected)
                    .on_click(click);
                if selected {
                    btn = btn.bg(tokens.accent_soft);
                }
                btn.into_any_element()
            } else {
                // A label of its own would be centred, and the icons would not stand in one line.
                let content = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_1()
                    .text_color(fg)
                    .child(Icon::new(icon).with_size(px(18.0)))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .child(label.clone()),
                    );
                let mut btn = Button::new(("shell-nav", index))
                    .ghost()
                    .rounded(px(999.0))
                    .accessibility_label(label)
                    .child(content)
                    .selected(selected)
                    .aria_selected(selected)
                    .w_full()
                    .h(px(40.0))
                    .on_click(click);
                if selected {
                    btn = btn.bg(tokens.accent_soft);
                }
                btn.into_any_element()
            };
            rail = rail.child(item);
        }
        rail
    }

    fn bottom_nav(
        &self,
        route: &Route,
        frosted_frame: bool,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let edge = if frosted_frame {
            tokens.sheet_edge
        } else {
            tokens.border
        };
        let mut bar = div()
            .id("shell-bottom-nav")
            .test_support()
            .relative()
            .flex()
            .flex_shrink_0()
            .overflow_hidden()
            .items_center()
            .justify_around()
            .w_full()
            .h(px(56.0))
            .px_2()
            .border_t_1()
            .border_color(edge);
        if frosted_frame {
            bar = bar.child(frosted(FrostLevel::Sheet));
        } else {
            bar = bar.bg(tokens.surface);
        }
        for (index, (kind, icon)) in nav::RAIL.into_iter().enumerate() {
            let selected = nav::rail_place(route.kind) == kind;
            let label = nav::rail_label(kind);
            let fg = if selected {
                tokens.accent_soft_ink
            } else {
                tokens.ink_muted
            };
            let mut item = icon_button(("shell-nav-bottom", index), icon, label)
                .rounded(px(999.0))
                .text_color(fg)
                .selected(selected)
                .aria_selected(selected)
                .on_click(cx.listener(move |shell: &mut Shell, _: &ClickEvent, _, cx| {
                    shell.ui.nav.go(nav::route(kind), cx);
                }));
            if selected {
                item = item.bg(tokens.accent_soft);
            }
            bar = bar.child(div().flex().flex_1().justify_center().child(item));
        }
        bar
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.start(window, cx);
        backdrop::sync(window, cx);
        let tokens = *Tokens::get(cx);
        let route = self.ui.nav.current(cx);
        if self.shown_route.as_ref() != Some(&route) || self.page.is_none() {
            let page = Registry::open(route.clone(), &self.ui, window, cx);
            self.page = Some(page);
            self.shown_route = Some(route.clone());
        }
        // The lobby reaches to the edges of the window: its frame is glass over the same blurred cover.
        let frosted_frame = matches!(route.kind, RouteKind::Player | RouteKind::Home);
        let shows_bar = !matches!(route.kind, RouteKind::Home | RouteKind::Player);
        if !shows_bar {
            self.player_bar = None;
        } else if self.player_bar.is_none() {
            let ui = self.ui.clone();
            self.player_bar = Some(cx.new(|cx| PlayerBar::new(ui, cx)));
        }
        let bar = self.player_bar.clone();
        let page = self.page.clone();
        let phone = f32::from(window.viewport_size().width) < 720.0;
        let wide = frame::wide(cx);
        let target = if wide { 220.0 } else { 56.0 };
        let still = cx.reduce_motion() || self.ui.engine.slices().theme.borrow().reduce_motion;
        let rail_width = if still {
            target
        } else {
            spring("shell-rail-width", target, Preset::Snappy, window, cx)
        };
        let top = self.top_bar(&route, frosted_frame, (!phone).then_some(wide), &tokens, cx);

        let mut page_area = div().flex_1().min_h_0().min_w_0().relative();
        if let Some(page) = page {
            page_area = page_area.child(page);
        }

        let mut root = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.ink)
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
        if frosted_frame {
            root = root.child(veil());
        }
        root = root.child(top);

        if phone {
            root = root.child(page_area);
            if let Some(bar) = bar {
                root = root.child(bar);
            }
            root = root.child(self.bottom_nav(&route, frosted_frame, &tokens, cx));
        } else {
            let body = div()
                .flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(self.rail(&route, rail_width, frosted_frame, &tokens, cx))
                .child(page_area);
            root = root.child(body);
            if let Some(bar) = bar {
                root = root.child(bar);
            }
        }
        root
    }
}
