//! First start: choose where the app keeps its files and where your music lives, connect it, pick a skin and scene, and open the lobby.

use au_contracts::engine::{HomeIntent, Intent};
use au_contracts::ids::PresetId;
use au_contracts::nav::RouteKind;
use au_contracts::provider::SourceKind;
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, button};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, home, t};
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    Length, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, px, text,
};

use crate::sources::{FormEvent, SourceForm};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Onboarding, |_route, ui, _window, cx| {
        OnboardingView::new(ui, cx).into()
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Local,
    Server,
    Both,
}

enum Step {
    /// Where the app keeps its own files. Only an installed desktop app asks.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    Place {
        place: Entity<crate::settings::location::Place>,
        _sub: Subscription,
    },
    ChooseWay,
    Local {
        way: Way,
        form: Entity<SourceForm>,
        _sub: Subscription,
    },
    Server {
        way: Way,
        kind: SourceKind,
        form: Entity<SourceForm>,
        _sub: Subscription,
    },
    Look {
        selected_skin: Option<String>,
        selected_preset: Option<PresetId>,
    },
}

struct OnboardingView {
    ui: UiCx,
    step: Step,
}

impl OnboardingView {
    fn new(ui: UiCx, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            follow(&ui.engine.slices().home, cx, |_: &mut Self, _, _| {});
            Self {
                ui,
                step: Self::first_step(cx),
            }
        })
    }

    #[cfg(any(target_family = "wasm", target_os = "android"))]
    fn first_step(_: &mut Context<Self>) -> Step {
        Step::ChooseWay
    }

    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    fn first_step(cx: &mut Context<Self>) -> Step {
        use crate::settings::location::{Place, Stay, place, undecided};

        if !undecided(cx) {
            return Step::ChooseWay;
        }
        let place = place(true, cx);
        let sub = cx.subscribe(&place, |view, _: Entity<Place>, _: &Stay, cx| {
            view.step = Step::ChooseWay;
            cx.notify();
        });
        Step::Place { place, _sub: sub }
    }

    fn choose_way(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        match way {
            Way::Local | Way::Both => self.show_local(way, window, cx),
            Way::Server => self.show_server(way, SourceKind::Subsonic, window, cx),
        }
    }

    fn show_local(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let form = SourceForm::new_create(self.ui.clone(), SourceKind::Local, false, window, cx);
        let sub = cx.subscribe_in(
            &form,
            window,
            move |view: &mut Self, _, event: &FormEvent, window, cx| match event {
                FormEvent::Saved => {
                    if way == Way::Both {
                        view.show_server(way, SourceKind::Subsonic, window, cx);
                    } else {
                        view.show_look(cx);
                    }
                }
                FormEvent::SwitchToServer => {
                    view.show_server(way, SourceKind::Subsonic, window, cx);
                }
                FormEvent::Cancelled => {
                    view.step = Step::ChooseWay;
                    cx.notify();
                }
            },
        );
        self.step = Step::Local { way, form, _sub: sub };
        cx.notify();
    }

    fn show_server(&mut self, way: Way, kind: SourceKind, window: &mut Window, cx: &mut Context<Self>) {
        let form = SourceForm::new_create(self.ui.clone(), kind, false, window, cx);
        let sub = cx.subscribe_in(
            &form,
            window,
            move |view: &mut Self, _, event: &FormEvent, _, cx| match event {
                FormEvent::Saved => view.show_look(cx),
                FormEvent::Cancelled => {
                    view.step = Step::ChooseWay;
                    cx.notify();
                }
                FormEvent::SwitchToServer => {}
            },
        );
        self.step = Step::Server {
            way,
            kind,
            form,
            _sub: sub,
        };
        cx.notify();
    }

    fn show_look(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Look {
            selected_skin: None,
            selected_preset: None,
        };
        cx.notify();
    }

    fn finish(&self, cx: &mut Context<Self>) {
        self.ui.nav.go(home(), cx);
    }

    fn render_choose_way(&self, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let options = [
            (
                "onboarding-way-local",
                Way::Local,
                IconName::Monitor,
                "sources.onboarding-way-local",
                "sources.onboarding-way-local-help",
            ),
            (
                "onboarding-way-server",
                Way::Server,
                IconName::Server,
                "sources.onboarding-way-server",
                "sources.onboarding-way-server-help",
            ),
            (
                "onboarding-way-both",
                Way::Both,
                IconName::MusicLibrary2,
                "sources.onboarding-way-both",
                "sources.onboarding-way-both-help",
            ),
        ];
        let mut cards = div().flex().flex_col().gap_3().w_full();
        for (id, way, icon_name, title_key, help_key) in options {
            let title = t!(title_key);
            let help = t!(help_key);
            cards = cards.child(
                Button::new(id)
                    .ghost()
                    .w_full()
                    .h(Length::Auto)
                    .min_h(px(72.0))
                    .p_4()
                    .justify_start()
                    .rounded(px(12.0))
                    .bg(tokens.surface)
                    .border_1()
                    .border_color(tokens.border)
                    .accessibility_label(title.clone())
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(40.0))
                                    .flex_shrink_0()
                                    .rounded(px(10.0))
                                    .bg(tokens.surface_raised)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(Icon::new(icon_name).with_size(px(20.0)).text_color(tokens.accent)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(tokens.ink)
                                            .child(title),
                                    )
                                    .child(div().text_size(px(13.0)).text_color(tokens.ink_muted).child(help)),
                            )
                            .child(
                                Icon::new(IconName::AltArrowRight)
                                    .with_size(px(16.0))
                                    .text_color(tokens.ink_subtle),
                            ),
                    )
                    .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                        view.choose_way(way, window, cx);
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_5()
            .w_full()
            .child(heading(
                "onboarding-title",
                t!("sources.onboarding-title"),
                "onboarding-subtitle",
                t!("sources.onboarding-subtitle"),
                tokens,
            ))
            .child(cards)
            .into_any_element()
    }

    fn render_local_step(
        &self,
        way: Way,
        form: &Entity<SourceForm>,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subtitle = if way == Way::Both {
            t!("sources.onboarding-step-both-local")
        } else {
            t!("sources.onboarding-step-local-help")
        };
        let header = div().flex().flex_wrap().items_center().justify_between().gap_2().child(
            button("onboarding-back", t!("sources.onboarding-back"))
                .ghost()
                .icon(Icon::new(IconName::ArrowLeft))
                .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                    view.step = Step::ChooseWay;
                    cx.notify();
                })),
        );
        #[cfg(target_family = "wasm")]
        let header = if way == Way::Both {
            header.child(
                button("onboarding-skip-local", t!("sources.onboarding-skip-local"))
                    .ghost()
                    .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                        view.show_server(Way::Both, SourceKind::Subsonic, window, cx);
                    })),
            )
        } else {
            header
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .child(header)
            .child(heading(
                "onboarding-local-title",
                t!("sources.onboarding-step-local-title"),
                "onboarding-local-subtitle",
                subtitle,
                tokens,
            ))
            .child(form.clone())
            .into_any_element()
    }

    fn render_server_step(
        &self,
        way: Way,
        kind: SourceKind,
        form: &Entity<SourceForm>,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let subtitle = if way == Way::Both {
            t!("sources.onboarding-step-both-server")
        } else {
            t!("sources.onboarding-step-server-help")
        };
        let back = button("onboarding-back", t!("sources.onboarding-back"))
            .ghost()
            .icon(Icon::new(IconName::ArrowLeft))
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                if way == Way::Both {
                    view.show_local(way, window, cx);
                } else {
                    view.step = Step::ChooseWay;
                    cx.notify();
                }
            }));

        let kinds = [
            (
                "onboarding-kind-subsonic",
                SourceKind::Subsonic,
                "sources.kind-subsonic",
            ),
            (
                "onboarding-kind-jellyfin",
                SourceKind::Jellyfin,
                "sources.kind-jellyfin",
            ),
            ("onboarding-kind-plugin", SourceKind::HttpPlugin, "sources.kind-plugin"),
        ];
        let mut chooser = div().flex().flex_wrap().gap_2();
        for (id, item_kind, label_key) in kinds {
            let selected = item_kind == kind;
            let btn = button(id, t!(label_key))
                .small()
                .rounded(px(999.0))
                .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                    if item_kind != kind {
                        view.show_server(way, item_kind, window, cx);
                    }
                }));
            let btn = if selected {
                btn.bg(tokens.accent_soft_fill())
                    .border_color(tokens.accent)
                    .text_color(tokens.accent_soft_ink)
            } else {
                btn
            };
            chooser = chooser.child(btn);
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .child(div().flex().child(back))
            .child(heading(
                "onboarding-server-title",
                t!("sources.onboarding-step-server-title"),
                "onboarding-server-subtitle",
                subtitle,
                tokens,
            ))
            .child(chooser)
            .child(form.clone())
            .into_any_element()
    }

    fn render_look_step(
        &self,
        selected_skin: Option<&str>,
        selected_preset: Option<PresetId>,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let home = self.ui.engine.slices().home.borrow().clone();
        let active_skin = selected_skin.unwrap_or(home.skin.id.as_str());

        let mut skin_row = div().flex().flex_wrap().gap_2();
        if home.skins.is_empty() {
            skin_row = skin_row.child(
                button("onboarding-skin-default", t!("sources.onboarding-skin-plain"))
                    .bg(tokens.accent_soft_fill())
                    .border_color(tokens.accent)
                    .text_color(tokens.accent_soft_ink),
            );
        } else {
            for (idx, skin) in home.skins.iter().enumerate() {
                let selected = skin.id == active_skin;
                let skin_value = skin.clone();
                let skin_id = skin.id.clone();
                let btn = button(("onboarding-skin", idx), SharedString::from(skin.name.clone())).on_click(
                    cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.ui.engine.dispatch(Intent::Home(HomeIntent::SaveSkin {
                            skin: skin_value.clone(),
                        }));
                        if let Step::Look { selected_skin, .. } = &mut view.step {
                            *selected_skin = Some(skin_id.clone());
                        }
                        cx.notify();
                    }),
                );
                let btn = if selected {
                    btn.bg(tokens.accent_soft_fill())
                        .border_color(tokens.accent)
                        .text_color(tokens.accent_soft_ink)
                } else {
                    btn
                };
                skin_row = skin_row.child(btn);
            }
        }

        let mut scene_row = div().flex().flex_wrap().gap_2();
        if home.presets.is_empty() {
            scene_row = scene_row.child(
                button("onboarding-scene-default", t!("sources.onboarding-scene-default"))
                    .bg(tokens.accent_soft_fill())
                    .border_color(tokens.accent)
                    .text_color(tokens.accent_soft_ink),
            );
        } else {
            for (idx, preset) in home.presets.iter().enumerate() {
                let selected = selected_preset.map_or(preset.active, |picked| picked == preset.id);
                let preset_id = preset.id;
                let btn = button(("onboarding-scene", idx), SharedString::from(preset.name.clone())).on_click(
                    cx.listener(move |view, _: &ClickEvent, _, cx| {
                        view.ui
                            .engine
                            .dispatch(Intent::Home(HomeIntent::Apply { preset: preset_id }));
                        if let Step::Look { selected_preset, .. } = &mut view.step {
                            *selected_preset = Some(preset_id);
                        }
                        cx.notify();
                    }),
                );
                let btn = if selected {
                    btn.bg(tokens.accent_soft_fill())
                        .border_color(tokens.accent)
                        .text_color(tokens.accent_soft_ink)
                } else {
                    btn
                };
                scene_row = scene_row.child(btn);
            }
        }

        let card = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("onboarding-skins-label")
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_muted)
                            .child(
                                Icon::new(IconName::Palette)
                                    .with_size(px(16.0))
                                    .text_color(tokens.accent),
                            )
                            .child(text!(t!("sources.onboarding-skins-label"))),
                    )
                    .child(skin_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("onboarding-scenes-label")
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens.ink_muted)
                            .child(
                                Icon::new(IconName::StarsMinimalistic)
                                    .with_size(px(16.0))
                                    .text_color(tokens.accent),
                            )
                            .child(text!(t!("sources.onboarding-scenes-label"))),
                    )
                    .child(scene_row),
            );

        div()
            .flex()
            .flex_col()
            .gap_5()
            .w_full()
            .child(heading(
                "onboarding-look-title",
                t!("sources.onboarding-look-title"),
                "onboarding-look-subtitle",
                t!("sources.onboarding-look-subtitle"),
                tokens,
            ))
            .child(card)
            .child(
                div().flex().justify_end().child(
                    button("onboarding-finish", t!("sources.onboarding-finish"))
                        .primary()
                        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                            view.finish(cx);
                        })),
                ),
            )
            .into_any_element()
    }
}

impl Render for OnboardingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let compact = f32::from(window.viewport_size().width) < 560.0;
        let pad_x = if compact { px(16.0) } else { px(24.0) };

        let content = match &self.step {
            #[cfg(not(any(target_family = "wasm", target_os = "android")))]
            Step::Place { place, .. } => div()
                .flex()
                .flex_col()
                .gap_5()
                .w_full()
                .child(heading(
                    "onboarding-place-title",
                    t!("sources.onboarding-place-title"),
                    "onboarding-place-subtitle",
                    t!("sources.onboarding-place-subtitle"),
                    tokens,
                ))
                .child(place.clone())
                .into_any_element(),
            Step::ChooseWay => self.render_choose_way(tokens, cx),
            Step::Local { way, form, .. } => self.render_local_step(*way, form, tokens, cx),
            Step::Server { way, kind, form, .. } => self.render_server_step(*way, *kind, form, tokens, cx),
            Step::Look {
                selected_skin,
                selected_preset,
            } => self.render_look_step(selected_skin.as_deref(), *selected_preset, tokens, cx),
        };

        div()
            .id("onboarding-page")
            .size_full()
            .overflow_y_scroll()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .px(pad_x)
            .py_6()
            .child(
                div()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(div().w_full().max_w(px(620.0)).child(content)),
            )
    }
}

fn heading(
    title_id: &'static str,
    title: SharedString,
    subtitle_id: &'static str,
    subtitle: SharedString,
    tokens: Tokens,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .id(title_id)
                .text_size(px(24.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink)
                .child(text!(title)),
        )
        .child(
            div()
                .id(subtitle_id)
                .text_size(px(14.0))
                .text_color(tokens.ink_muted)
                .child(text!(subtitle)),
        )
        .into_any_element()
}
