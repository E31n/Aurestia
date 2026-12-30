//! Browse plugin releases and manage the programs in the plugin folder.

mod catalog;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use au_contracts::engine::{
    Intent, PluginChange, PluginOption, PluginOptionKind, PluginState, PluginStatus, SourceIntent,
};
use au_contracts::nav::Route;
use au_contracts::platform::Secret;
use au_ui_kit::controls::{
    ButtonVariants as _, Sizable as _, button, card, empty_state, field, field_state, icon, icon_button, segmented,
    switch_only,
};
use au_ui_kit::{IconName, Tokens, UiCx, follow, t, type_size};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, TestSupportExt as _, Window, div,
    px, text,
};

pub(super) fn list(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        follow(&ui.engine.slices().sources, cx, |_: &mut PluginsView, _, _| {});
        follow(&ui.engine.slices().settings, cx, |_: &mut PluginsView, _, _| {});
        let browsing = ui.engine.slices().sources.borrow().plugins.is_empty();
        PluginsView {
            ui,
            browsing,
            browser: catalog::Browser::new(window, cx),
            open: BTreeSet::new(),
            fields: BTreeMap::new(),
        }
    })
    .into()
}

type Place = (String, String);

struct PluginsView {
    ui: UiCx,
    browsing: bool,
    browser: catalog::Browser,
    /// Whose settings are shown.
    open: BTreeSet<String>,
    fields: BTreeMap<Place, (Entity<InputState>, Subscription)>,
}

impl PluginsView {
    fn change(&self, change: PluginChange) {
        self.ui.engine.dispatch(Intent::Source(SourceIntent::Plugin { change }));
    }

    fn set(&self, plugin: &str, key: &str, value: &str) {
        let value = (!value.is_empty()).then(|| Secret::new(value));
        // Empty IDs are reserved for host controls. A script option must never
        // receive or overwrite the updater's private release credential.
        if plugin.is_empty() {
            return self.change(PluginChange::UpdateAccess { value });
        }
        self.change(PluginChange::Set {
            id: plugin.to_owned(),
            key: key.to_owned(),
            value,
        });
    }

    fn plugin(
        &mut self,
        index: usize,
        plugin: &PluginStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let compact = window.viewport_size().width < px(620.);
        let id = plugin.id.clone();
        let readable =
            !plugin.icon.is_empty() || !plugin.version.is_empty() || plugin.state == PluginState::Off || plugin.on;
        let sign = if IconName::from_name(&plugin.icon).is_some() {
            icon(&plugin.icon)
        } else {
            icon(IconName::Widget.name())
        };
        let mut about: Vec<String> = Vec::new();
        if !plugin.version.is_empty() {
            about.push(plugin.version.clone());
        }
        if !plugin.author.is_empty() {
            about.push(t!("settings.plugins.by", name = plugin.author.clone()).to_string());
        }
        let line = |id: &'static str, place: usize, words: SharedString, ink| {
            div()
                .min_w_0()
                .text_size(type_size(13.5))
                .line_height(type_size(20.))
                .text_color(ink)
                .child(text!(id = (id, place), words))
        };
        let mut words = div().flex().flex_1().min_w_0().flex_col().gap(px(5.)).child(
            div()
                .flex()
                .items_baseline()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .text_size(type_size(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(SharedString::from(plugin.name.clone()))),
                )
                .child(
                    div()
                        .text_size(type_size(13.0))
                        .text_color(tokens.ink_subtle)
                        .child(about.join("  ")),
                ),
        );
        if !plugin.description.is_empty() {
            words = words.child(line(
                "plugin-about",
                index,
                plugin.description.clone().into(),
                tokens.ink_muted,
            ));
        }
        // One whose files cannot be read is neither.
        if readable {
            let (label, ink) = match &plugin.reaches {
                Some(hosts) if hosts.is_empty() => (t!("settings.plugins.reaches-nothing"), tokens.ink_subtle),
                Some(hosts) => (
                    t!("settings.plugins.reaches", hosts = hosts.join(", ")),
                    tokens.ink_subtle,
                ),
                None => (t!("settings.plugins.program"), tokens.warning),
            };
            words = words.child(line("plugin-reaches", index, label, ink));
        }
        words = match &plugin.state {
            PluginState::Starting => words.child(line(
                "plugin-state",
                index,
                t!("settings.plugins.starting"),
                tokens.ink_muted,
            )),
            PluginState::Running => words.child(line(
                "plugin-state",
                index,
                t!("settings.plugins.running"),
                tokens.positive,
            )),
            PluginState::Failed { message } => words.child(line(
                "plugin-state",
                index,
                t!("settings.plugins.failed", message = message.clone()),
                tokens.danger,
            )),
            _ => words,
        };
        let mut actions = div()
            .flex()
            .flex_wrap()
            .max_w_full()
            .flex_shrink_0()
            .items_center()
            .gap_3();
        if matches!(plugin.state, PluginState::Failed { .. }) {
            actions = actions.child(
                button(("plugin-again", index), t!("settings.plugins.again"))
                    .ghost()
                    .on_click(cx.listener(|view, _: &ClickEvent, _, _| view.change(PluginChange::Reload))),
            );
        }
        if let Some(page) = plugin.page.clone() {
            actions = actions.child(
                button(("plugin-page", index), t!("settings.plugins.page"))
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            );
        }
        let open = self.open.contains(&id);
        if !plugin.options.is_empty() {
            let of = id.clone();
            actions = actions.child(
                icon_button(
                    ("plugin-settings", index),
                    IconName::Tuning2,
                    t!("settings.plugins.settings"),
                )
                .aria_expanded(open)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    if !view.open.remove(&of) {
                        view.open.insert(of.clone());
                    }
                    cx.notify();
                })),
            );
        }
        if readable {
            let of = id.clone();
            let engine = self.ui.engine.clone();
            let label = t!("settings.plugins.switch", name = plugin.name.clone());
            actions = actions.child(div().id(("plugin-switch-slot", index)).test_support().child(
                switch_only(("plugin-switch", index), label, plugin.on).on_change(move |on, _, _| {
                    engine.dispatch(Intent::Source(SourceIntent::Plugin {
                        change: PluginChange::Toggle {
                            id: of.clone(),
                            on: *on,
                        },
                    }));
                }),
            ));
        }
        let head = div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .size(px(40.0))
                    .items_center()
                    .justify_center()
                    .rounded(px(10.0))
                    .bg(if plugin.on {
                        tokens.accent_soft
                    } else {
                        tokens.ink.opacity(0.06)
                    })
                    .text_color(if plugin.on {
                        tokens.accent_soft_ink
                    } else {
                        tokens.ink_muted
                    })
                    .child(sign.with_size(px(20.0))),
            )
            .child(words);
        let head = if compact {
            div().flex().flex_col().gap_3().child(head).child(actions)
        } else {
            head.child(actions)
        };
        let mut whole = card(cx)
            .id(("plugin", index))
            .flex()
            .flex_col()
            .gap_4()
            .p(px(if compact { 12. } else { 18. }))
            .child(head);
        if open {
            let mut options = div()
                .flex()
                .flex_col()
                .gap_4()
                .pt_4()
                .border_t_1()
                .border_color(tokens.border);
            for (place, option) in plugin.options.iter().enumerate() {
                let control = self.option(&id, index * 100 + place, option, window, cx);
                let mut said = div().flex().min_w_0().flex_col().gap_1().child(
                    div().text_base().font_weight(FontWeight::MEDIUM).child(text!(
                        id = ("plugin-option-label", place),
                        SharedString::from(option.label.clone())
                    )),
                );
                if !option.help.is_empty() {
                    said = said.child(line(
                        "plugin-option-help",
                        place,
                        option.help.clone().into(),
                        tokens.ink_muted,
                    ));
                }
                let row = div().flex().min_w_0().gap_3();
                let row = if compact && option.kind != PluginOptionKind::Switch {
                    row.flex_col().child(said)
                } else {
                    row.items_center().child(said.flex_1())
                };
                options = options.child(row.child(control));
            }
            whole = whole.child(options);
        }
        whole.into_any_element()
    }

    fn option(
        &mut self,
        plugin: &str,
        index: usize,
        option: &PluginOption,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = SharedString::from(option.label.clone());
        let (id, key) = (plugin.to_owned(), option.key.clone());
        match &option.kind {
            PluginOptionKind::Switch => {
                let weak = cx.weak_entity();
                switch_only(("plugin-option", index), label, option.value == "true")
                    .on_change(move |on, _, cx| {
                        let value = if *on { "true" } else { "false" };
                        let _ = weak.update(cx, |view, _| view.set(&id, &key, value));
                    })
                    .into_any_element()
            }
            PluginOptionKind::Choice { options } => {
                let weak = cx.weak_entity();
                let chosen = options.iter().position(|one| *one == option.value).unwrap_or(0);
                let values = options.clone();
                let names: Vec<SharedString> = options.iter().map(|one| one.clone().into()).collect();
                segmented(("plugin-option", index), label, names, chosen)
                    .on_choose(move |index, _, cx| {
                        if let Some(value) = values.get(index) {
                            let _ = weak.update(cx, |view, _| view.set(&id, &key, value));
                        }
                    })
                    .into_any_element()
            }
            _ => {
                let secret = option.kind == PluginOptionKind::Secret;
                let place = (id.clone(), key.clone());
                if !self.fields.contains_key(&place) {
                    let hint = if secret && option.kept {
                        t!("settings.plugins.kept")
                    } else {
                        t!("settings.plugins.empty")
                    };
                    let state = field_state(hint, window, cx);
                    let value = option.value.clone();
                    state.update(cx, |state, cx| {
                        state.set_masked(secret, window, cx);
                        state.set_value(value, window, cx);
                    });
                    let events = cx.subscribe_in(&state, window, move |view, state, event: &InputEvent, window, cx| {
                        if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            return;
                        }
                        let value = state.read(cx).value().trim().to_owned();
                        if view.known(&id, &key) == Some(value.clone()) || (secret && value.is_empty()) {
                            return;
                        }
                        view.set(&id, &key, &value);
                        if secret {
                            state.update(cx, |state, cx| {
                                state.set_placeholder(t!("settings.plugins.kept"), window, cx);
                                state.set_value("", window, cx);
                            });
                        }
                    });
                    self.fields.insert(place.clone(), (state, events));
                }
                let mut row = div().flex().min_w_0().max_w_full().items_center().gap_2();
                if let Some((state, _)) = self.fields.get(&place) {
                    row = row.child(
                        field(state, label)
                            .id(("plugin-option", index))
                            .large()
                            .min_w_0()
                            .max_w_full()
                            .w(px(260.0)),
                    );
                }
                if secret && option.kept {
                    let (id, key) = place;
                    row = row.child(
                        icon_button(
                            ("plugin-forget", index),
                            IconName::TrashBinMinimalistic,
                            t!("settings.plugins.forget"),
                        )
                        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                            view.set(&id, &key, "");
                            view.fields.remove(&(id.clone(), key.clone()));
                            cx.notify();
                        })),
                    );
                }
                row.into_any_element()
            }
        }
    }

    /// What the engine has for a setting that is no secret.
    fn known(&self, plugin: &str, key: &str) -> Option<String> {
        let sources = self.ui.engine.slices().sources.borrow();
        let plugin = sources.plugins.iter().find(|one| one.id == plugin)?;
        let option = plugin.options.iter().find(|option| option.key == key)?;
        (option.kind != PluginOptionKind::Secret).then(|| option.value.clone())
    }
}

impl Render for PluginsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let sources = self.ui.engine.slices().sources.borrow().clone();
        let Some(folder) = sources.plugin_folder.clone() else {
            return div()
                .text_size(type_size(13.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("settings.plugins.not-here")))
                .into_any_element();
        };
        let mut page = div().w_full().flex().flex_col().gap_4().child(
            div()
                .max_w(px(640.0))
                .text_size(type_size(13.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("settings.plugins.help"))),
        );
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                button("plugins-folder", t!("settings.plugins.folder"))
                    .icon(IconName::Folder)
                    .on_click(move |_, _, cx| cx.open_with_system(Path::new(&folder))),
            )
            .child(
                button("plugins-reload", t!("settings.plugins.reload"))
                    .ghost()
                    .icon(IconName::Refresh)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, _| view.change(PluginChange::Reload))),
            );
        if !sources.plugins.is_empty() {
            let label = if self.browsing {
                t!("settings.plugins.close")
            } else {
                t!("settings.plugins.find")
            };
            actions = actions.child(
                button("plugins-find", label)
                    .aria_expanded(self.browsing)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.browsing = !view.browsing;
                        if !view.browsing {
                            view.browser.clear(cx);
                        }
                        cx.notify();
                    })),
            );
        }
        page = page.child(actions);
        if self.ui.engine.slices().settings.borrow().plugins_auto_update() || sources.plugin_update_access {
            let access = PluginOption {
                key: "release-access".into(),
                label: t!("settings.plugins.access").to_string(),
                help: String::new(),
                kind: PluginOptionKind::Secret,
                value: String::new(),
                kept: sources.plugin_update_access,
            };
            let input = self.option("", usize::MAX, &access, window, cx);
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(text!(t!("settings.plugins.access")))
                    .child(
                        div()
                            .text_size(type_size(13.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(t!("settings.plugins.access-help"))),
                    )
                    .child(input),
            );
        }
        page = Self::install_status(page, &sources, &tokens);
        if self.browsing || sources.plugins.is_empty() {
            page = page.child(self.catalog(&sources, cx));
        }
        if sources.plugins.is_empty() {
            return page
                .child(div().h(px(260.0)).child(empty_state(
                    IconName::Widget,
                    t!("settings.plugins.none-title"),
                    t!("settings.plugins.none-help"),
                )))
                .into_any_element();
        }
        if self.browsing {
            page = page.child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("settings.plugins.installed"))),
            );
        }
        for (index, plugin) in sources.plugins.iter().enumerate() {
            page = page.child(self.plugin(index, plugin, window, cx));
        }
        page.into_any_element()
    }
}
