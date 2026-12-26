//! The Settings screen: pages on the left, plain rows on the right, search on top.

use std::collections::BTreeMap;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants as _, Selectable as _, Sizable as _, empty_state, field, field_state, icon, icon_button,
};
use au_ui_kit::{Control, IconName, Registry, Tokens, UiCx, ViewFactory, follow, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px, text,
};

use super::controls::KeyControl;
use super::format::{format_value, is_changed};
use super::privacy::{PrivacyWidget, privacy_widgets, widget_matches, widget_row};

enum RowControl {
    Key(SettingKey),
    Custom(ViewFactory),
}

struct RowData {
    label: &'static str,
    help: &'static str,
    control: RowControl,
}

struct PageData {
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    rows: Vec<RowData>,
}

struct Section<'a> {
    page: &'a PageData,
    rows: Vec<&'a RowData>,
    widgets: Vec<&'a PrivacyWidget>,
}

pub(super) struct SettingsView {
    ui: UiCx,
    pages: Vec<PageData>,
    controls: BTreeMap<SettingKey, Entity<KeyControl>>,
    custom: BTreeMap<&'static str, AnyView>,
    search: Entity<InputState>,
    query: String,
    active: String,
    _search: Subscription,
}

impl SettingsView {
    pub(super) fn new(ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let pages: Vec<PageData> = Registry::get(cx)
            .pages()
            .iter()
            .map(|page| PageData {
                id: page.id,
                title: page.title,
                icon: page.icon,
                rows: page
                    .rows
                    .iter()
                    .map(|row| RowData {
                        label: row.label,
                        help: row.help,
                        control: match &row.control {
                            Control::Key(key) => RowControl::Key(key.clone()),
                            Control::Custom(factory) => RowControl::Custom(*factory),
                        },
                    })
                    .collect(),
            })
            .collect();
        // Palette routes carry a stable page id or row label key, never translated text.
        let target = ui.nav.current(cx).text.unwrap_or_default();
        let active = pages
            .iter()
            .find(|page| page.id == target)
            .or_else(|| pages.first())
            .map(|page| page.id.to_owned())
            .unwrap_or_default();
        let query = pages
            .iter()
            .flat_map(|page| &page.rows)
            .find(|row| row.label == target)
            .map(|row| t!(row.label).to_string())
            .unwrap_or_default();
        let placeholder = t!("settings.search-placeholder");
        cx.new(|cx| {
            let search = field_state(placeholder, window, cx);
            if !query.is_empty() {
                search.update(cx, |state, cx| state.set_value(query.clone(), window, cx));
            }
            let search_events = cx.subscribe_in(
                &search,
                window,
                |view: &mut SettingsView,
                 input: &Entity<InputState>,
                 event: &InputEvent,
                 _window: &mut Window,
                 cx: &mut Context<SettingsView>| {
                    if matches!(event, InputEvent::Change) {
                        view.query = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            );
            follow(&ui.engine.slices().settings, cx, |_: &mut SettingsView, _, cx| {
                cx.notify()
            });
            follow(&ui.engine.slices().widgets, cx, |_: &mut SettingsView, _, cx| {
                cx.notify()
            });
            let mut controls = BTreeMap::new();
            let mut custom = BTreeMap::new();
            for page in &pages {
                for row in &page.rows {
                    match &row.control {
                        RowControl::Key(key) => {
                            controls
                                .entry(key.clone())
                                .or_insert_with(|| KeyControl::new(key.clone(), row.label, ui.clone(), window, cx));
                        }
                        RowControl::Custom(factory) => {
                            let view = (*factory)(settings_route(), ui.clone(), window, cx);
                            custom.insert(row.label, view);
                        }
                    }
                }
            }
            Self {
                ui,
                pages,
                controls,
                custom,
                search,
                query,
                active,
                _search: search_events,
            }
        })
    }

    fn reset_button(&self, key: &SettingKey, label: &gpui_kit::SharedString) -> Button {
        let title = t!("settings.reset", name = label.to_string());
        let engine = self.ui.engine.clone();
        let key = key.clone();
        icon_button(format!("reset-{key}"), IconName::UndoLeftRound, title).on_click(move |_, _, _| {
            engine.dispatch(Intent::Settings(SettingsIntent::Reset { key: key.clone() }));
        })
    }

    fn row_element(&self, row: &RowData, settings: &SettingsSlice, cx: &mut Context<Self>) -> AnyElement {
        let tokens = *Tokens::get(cx);
        if row.help.is_empty()
            && let RowControl::Custom(_) = &row.control
            && let Some(view) = self.custom.get(row.label)
        {
            return div().w_full().child(view.clone()).into_any_element();
        }
        let label = t!(row.label);
        let help = t!(row.help);
        let mut side = div()
            .flex()
            .items_center()
            .justify_end()
            .gap_3()
            .max_w(px(520.0))
            .flex_shrink_0();
        match &row.control {
            RowControl::Key(key) => {
                if let Some(control) = self.controls.get(key) {
                    side = side.child(control.clone());
                }
                if is_changed(key, settings) {
                    let default = format_value(key, &key.default_value());
                    let default_text = t!("settings.default-value", value = default.to_string());
                    side = side.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(tokens.ink_subtle)
                                    .child(text!(default_text)),
                            )
                            .child(self.reset_button(key, &label)),
                    );
                }
            }
            RowControl::Custom(_) => {
                if let Some(view) = self.custom.get(row.label) {
                    side = side.child(view.clone());
                }
            }
        }
        div()
            .id(format!("settings-row-{}", row.label))
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .py_3()
            .border_b_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().text_size(px(14.0)).text_color(tokens.ink).child(text!(label)))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(help)),
                    ),
            )
            .child(side)
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let settings = self.ui.engine.slices().settings.borrow().clone();
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        let widget_rows = privacy_widgets(widgets.as_ref());
        let query = self.query.trim().to_lowercase();

        let mut sections: Vec<Section<'_>> = Vec::new();
        if query.is_empty() {
            let page = self
                .pages
                .iter()
                .find(|page| page.id == self.active)
                .or_else(|| self.pages.first());
            if let Some(page) = page {
                let widgets: Vec<&PrivacyWidget> = if page.id == "privacy" {
                    widget_rows.iter().collect()
                } else {
                    Vec::new()
                };
                sections.push(Section {
                    page,
                    rows: page.rows.iter().collect(),
                    widgets,
                });
            }
        } else {
            for page in &self.pages {
                let rows: Vec<&RowData> = page.rows.iter().filter(|row| row_matches(row, &query)).collect();
                let widgets: Vec<&PrivacyWidget> = if page.id == "privacy" {
                    widget_rows
                        .iter()
                        .filter(|widget| widget_matches(widget, &query))
                        .collect()
                } else {
                    Vec::new()
                };
                if !rows.is_empty() || !widgets.is_empty() {
                    sections.push(Section { page, rows, widgets });
                }
            }
        }

        let mut sidebar = div()
            .id("settings-pages")
            .flex()
            .flex_col()
            .gap_1()
            .w(px(244.0))
            .flex_shrink_0()
            .px_3()
            .py_4()
            .border_r_1()
            .border_color(tokens.border);
        for page in &self.pages {
            let selected = query.is_empty() && page.id == self.active;
            let title = t!(page.title);
            let content = div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .px_1()
                .child(icon(page.icon).with_size(px(18.0)))
                .child(div().text_size(px(14.0)).child(title.clone()));
            let page_id = page.id;
            sidebar = sidebar.child(
                Button::new(format!("settings-page-{}", page.id))
                    .ghost()
                    .accessibility_label(title)
                    .child(content)
                    .selected(selected)
                    .aria_selected(selected)
                    .w_full()
                    .h(px(36.0))
                    .justify_start()
                    .on_click(cx.listener(move |view: &mut SettingsView, _: &ClickEvent, window, cx| {
                        view.active = page_id.to_owned();
                        view.query.clear();
                        view.search.update(cx, |state, cx| state.set_value("", window, cx));
                        cx.notify();
                    })),
            );
        }

        let mut content = div().flex().flex_col().gap_2().w_full();
        if sections.is_empty() {
            content = content.child(div().h(px(260.0)).child(empty_state(
                IconName::Search,
                t!("settings.search-empty-title"),
                t!("settings.search-empty-help"),
            )));
        } else {
            for section in &sections {
                let mut block = div()
                    .id(format!("settings-section-{}", section.page.id))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pb_4()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .py_2()
                            .child(text!(t!(section.page.title))),
                    );
                for row in &section.rows {
                    block = block.child(self.row_element(row, settings.as_ref(), cx));
                }
                for widget in &section.widgets {
                    block = block.child(widget_row(widget, settings.as_ref(), tokens));
                }
                content = content.child(block);
            }
        }

        let search = div()
            .id("settings-top")
            .flex_shrink_0()
            .px_6()
            .py_4()
            .border_b_1()
            .border_color(tokens.border)
            .child(
                field(&self.search, t!("settings.search-label"))
                    .id("settings-search")
                    .w(px(420.0)),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(search)
            .child(
                div().flex().flex_1().min_h_0().w_full().child(sidebar).child(
                    div()
                        .id("settings-content")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_6()
                        .py_4()
                        .child(content),
                ),
            )
    }
}

fn settings_route() -> Route {
    Route {
        kind: RouteKind::Settings,
        id: None,
        text: None,
    }
}

fn row_matches(row: &RowData, query: &str) -> bool {
    let label = t!(row.label).to_lowercase();
    label.contains(query) || (!row.help.is_empty() && t!(row.help).to_lowercase().contains(query))
}

pub(super) fn lobbies(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| Lobbies(ui)).into()
}

struct Lobbies(UiCx);

impl Render for Lobbies {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let nav = self.0.nav.clone();
        au_ui_kit::controls::button("settings-lobbies", t!("shell.page-customise"))
            .on_click(move |_, _, cx| nav.go(crate::nav::route(RouteKind::Customise), cx))
    }
}
