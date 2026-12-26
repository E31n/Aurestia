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
            Self {
                ui,
                pages,
                controls: BTreeMap::new(),
                custom: BTreeMap::new(),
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

    fn row_element(&self, row: &RowData, settings: &SettingsSlice, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let mut stacked = narrow;
        let mut description = div().min_w_0().flex().flex_col().gap_1();
        let control = match &row.control {
            RowControl::Key(key) => {
                stacked |= matches!(key, SettingKey::ShuffleRules | SettingKey::LyricsTranslateService);
                self.controls.get(key).map(|view| view.clone().into_any_element())
            }
            RowControl::Custom(_) => {
                stacked |= matches!(
                    row.label,
                    "settings.about.licences-label"
                        | "settings.shortcuts.row-label"
                        | "settings.scrobble.listenbrainz-label"
                        | "settings.scrobble.lastfm-label"
                );
                let view = self.custom.get(row.label).cloned();
                if row.help.is_empty() {
                    return div().w_full().children(view).into_any_element();
                }
                view.map(IntoElement::into_any_element)
            }
        };
        let label = t!(row.label);
        description = description
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink)
                    .child(text!(label.clone())),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(t!(row.help))),
            );
        if let RowControl::Key(key) = &row.control
            && is_changed(key, settings)
        {
            let default = format_value(key, &key.default_value());
            let default_text = t!("settings.default-value", value = default.to_string());
            description = description.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(self.reset_button(key, &label))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_subtle)
                            .child(text!(default_text)),
                    ),
            );
        }
        let row = div().id(format!("settings-row-{}", row.label)).flex().w_full().py_3();
        if stacked {
            row.flex_col()
                .gap_2()
                .child(description)
                .children(control)
                .into_any_element()
        } else {
            row.items_center()
                .justify_between()
                .gap_4()
                .child(description.flex_1())
                .child(div().flex_shrink_0().flex().items_center().children(control))
                .into_any_element()
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let settings = self.ui.engine.slices().settings.borrow().clone();
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        let query = self.query.trim().to_lowercase();
        let width = f32::from(window.viewport_size().width);
        let narrow = width < 960.0;
        // Reserve room for the app rail and the section list before laying out a row.
        let rail = if width < 720.0 {
            0.0
        } else if width < 1100.0 {
            56.0
        } else {
            220.0
        };
        let stacked = width - rail - if narrow { 56.0 } else { 324.0 } < 540.0;
        let widget_rows = if !query.is_empty() || self.active == "privacy" {
            privacy_widgets(widgets.as_ref())
        } else {
            Vec::new()
        };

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

        // Build expensive editors on first use. Keep their input and focus state across searches.
        for row in sections.iter().flat_map(|section| &section.rows) {
            match &row.control {
                RowControl::Key(key) => {
                    self.controls
                        .entry(key.clone())
                        .or_insert_with(|| KeyControl::new(key.clone(), row.label, self.ui.clone(), window, cx));
                }
                RowControl::Custom(factory) => {
                    self.custom
                        .entry(row.label)
                        .or_insert_with(|| factory(settings_route(), self.ui.clone(), window, cx));
                }
            }
        }

        let mut pages = div().id("settings-pages").flex().gap_1().min_h_0();
        pages = if narrow {
            pages.w_full().overflow_x_scroll()
        } else {
            pages.flex_col().flex_1().overflow_y_scroll()
        };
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
            let button = Button::new(format!("settings-page-{}", page.id))
                .ghost()
                .accessibility_label(title)
                .child(content)
                .selected(selected)
                .aria_selected(selected)
                .flex_shrink_0()
                .h(px(if narrow { 44.0 } else { 36.0 }))
                .justify_start()
                .on_click(cx.listener(move |view: &mut SettingsView, _: &ClickEvent, window, cx| {
                    view.active = page_id.to_owned();
                    view.query.clear();
                    view.search.update(cx, |state, cx| state.set_value("", window, cx));
                    cx.notify();
                }));
            pages = pages.child(if narrow { button } else { button.w_full() });
        }

        let search = div().id("settings-top").flex_shrink_0().child(
            field(&self.search, t!("settings.search-label"))
                .id("settings-search")
                .w_full(),
        );
        let sidebar = div()
            .flex()
            .flex_col()
            .gap_3()
            .flex_shrink_0()
            .px_3()
            .pt_4()
            .pb_2()
            .child(search)
            .child(pages);
        let sidebar = if narrow { sidebar.w_full() } else { sidebar.w(px(244.0)) };
        let mut content = div().flex().flex_col().gap_2().w_full().max_w(px(820.0));
        if sections.is_empty() {
            content = content.child(div().h(px(260.0)).child(empty_state(
                IconName::Search,
                t!("settings.search-empty-title"),
                t!("settings.search-empty-help"),
            )));
        } else {
            for section in &sections {
                let block = div()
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
                let mut rows = div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .bg(tokens.surface)
                    .rounded(px(14.0))
                    .px_4()
                    .py_1();
                for row in &section.rows {
                    rows = rows.child(self.row_element(row, settings.as_ref(), stacked, cx));
                }
                for widget in &section.widgets {
                    rows = rows.child(widget_row(widget, settings.as_ref(), tokens));
                }
                content = content.child(block.child(rows));
            }
        }

        let body = div().size_full().flex().bg(tokens.background).text_color(tokens.ink);
        let body = if narrow { body.flex_col() } else { body };
        let content_id = if query.is_empty() {
            self.active.as_str()
        } else {
            "search"
        };
        body.child(sidebar).child(
            div()
                .id(format!("settings-content-{content_id}"))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(if narrow { 12.0 } else { 24.0 }))
                .py_4()
                .child(content),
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
