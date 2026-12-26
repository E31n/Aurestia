//! The Settings screen: pages on the left, plain rows on the right, search on top.

use std::collections::BTreeMap;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants as _, IconSized as _, Selectable as _, Sizable as _, empty_state, field, field_state, icon,
    icon_button,
};
use au_ui_kit::{Control, IconName, Registry, Tokens, UiCx, ViewFactory, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Icon, button::Button};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    px, text,
};

use super::controls::KeyControl;
use super::format::{format_value, is_changed};
use super::privacy::{PrivacyWidget, privacy_widgets, widget_matches, widget_row};

struct Dictionary;

impl Render for Dictionary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().children(au_ui_kit::optional::install_button("ja", cx))
    }
}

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
    modified: bool,
    _search: Subscription,
}

impl SettingsView {
    pub(super) fn new(ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let mut pages: Vec<PageData> = Registry::get(cx)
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
        if au_ui_kit::optional::available("ja", cx)
            && let Some(page) = pages.iter_mut().find(|page| page.id == "lyrics")
        {
            page.rows.push(RowData {
                label: "settings.dictionary-label",
                help: "settings.dictionary-help",
                control: RowControl::Custom(|_, _, _, cx| cx.new(|_| Dictionary).into()),
            });
        }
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
            follow(&ui.engine.slices().settings, cx, |_: &mut SettingsView, _, _| {});
            follow(&ui.engine.slices().widgets, cx, |_: &mut SettingsView, _, _| {});
            Self {
                ui,
                pages,
                controls: BTreeMap::new(),
                custom: BTreeMap::new(),
                search,
                query,
                active,
                modified: false,
                _search: search_events,
            }
        })
    }

    fn reset_button(&self, key: &SettingKey, label: &gpui_kit::SharedString) -> Button {
        let title = t!("settings.reset", name = label.to_string());
        let engine = self.ui.engine.clone();
        let key = key.clone();
        icon_button(format!("reset-{key}"), IconName::UndoLeftRound, title)
            .sized(px(22.), px(14.))
            .on_click(move |_, _, _| {
                engine.dispatch(Intent::Settings(SettingsIntent::Reset { key: key.clone() }));
            })
    }

    fn row_element(&self, row: &RowData, settings: &SettingsSlice, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let mut stacked = narrow;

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
        let mut heading = div().flex().flex_wrap().items_center().gap_2().min_h(px(22.)).child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tokens.ink)
                .child(text!(label.clone())),
        );
        if let RowControl::Key(key) = &row.control
            && is_changed(key, settings)
        {
            let default = format_value(key, &key.default_value());
            let default_text = t!("settings.default-value", value = default.to_string());
            heading = heading.child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .text_size(px(12.))
                    .text_color(tokens.ink_muted)
                    .child(self.reset_button(key, &label))
                    .child(div().min_w_0().child(text!(default_text))),
            );
        }
        let description = div().min_w_0().flex().flex_col().gap(px(2.)).child(heading).child(
            div()
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(tokens.ink_muted)
                .child(text!(t!(row.help))),
        );
        let row = div()
            .id(format!("settings-row-{}", row.label))
            .flex()
            .w_full()
            .py(px(if narrow { 11. } else { 8. }));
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
        let filtering = self.modified || !query.is_empty();
        let changed = |row: &RowData| matches!(&row.control, RowControl::Key(key) if settings.values.contains_key(key) && is_changed(key, &settings));
        let count = self
            .pages
            .iter()
            .flat_map(|page| &page.rows)
            .filter(|row| changed(row))
            .count();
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
        let widget_rows = if !self.modified && (!query.is_empty() || self.active == "privacy") {
            privacy_widgets(widgets.as_ref())
        } else {
            Vec::new()
        };

        let mut sections: Vec<Section<'_>> = Vec::new();
        if !filtering {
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
                let rows: Vec<&RowData> = page
                    .rows
                    .iter()
                    .filter(|row| {
                        (!self.modified || changed(row)) && (query.is_empty() || row_matches(page, row, &query))
                    })
                    .collect();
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

        let mut pages = div().id("settings-pages").flex().gap(px(3.)).min_h_0();
        pages = if narrow {
            pages.w_full().overflow_x_scroll()
        } else {
            pages.flex_col().flex_1().overflow_y_scroll()
        };
        let changed_label = t!("settings.modified");
        let modified = Button::new("settings-modified")
            .ghost()
            .accessibility_label(t!("settings.modified-count", count = count.to_string()))
            .selected(self.modified)
            .aria_selected(self.modified)
            .h(px(if narrow { 40. } else { 34. }))
            .flex_shrink_0()
            .justify_start()
            .rounded(px(7.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .child(Icon::new(IconName::Filter).with_size(px(16.)))
                    .child(div().text_size(px(13.)).child(changed_label))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(tokens.ink_muted)
                            .child(count.to_string()),
                    ),
            )
            .on_click(cx.listener(|view: &mut Self, _, _, cx| {
                view.modified = !view.modified;
                cx.notify();
            }));
        pages = pages.child(if narrow { modified } else { modified.w_full() });
        for (i, page) in self.pages.iter().enumerate() {
            if !narrow && (i == 0 || page.id == "shortcuts") {
                pages = pages.child(
                    div()
                        .mx_2()
                        .my_2()
                        .h(px(1.))
                        .flex_shrink_0()
                        .bg(tokens.ink.opacity(0.10)),
                );
            }
            let selected = !filtering && page.id == self.active;
            let fg = if selected {
                tokens.accent_soft_ink
            } else {
                tokens.ink_muted
            };
            let title = t!(page.title);
            let content = div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .px_1()
                .text_color(fg)
                .child(icon(page.icon).with_size(px(16.)))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .child(title.clone()),
                );
            let page_id = page.id;
            let mut button = Button::new(format!("settings-page-{}", page.id))
                .ghost()
                .accessibility_label(title)
                .child(content)
                .selected(selected)
                .aria_selected(selected)
                .flex_shrink_0()
                .h(px(if narrow { 40. } else { 34. }))
                .rounded(px(7.))
                .justify_start()
                .on_click(cx.listener(move |view: &mut Self, _: &ClickEvent, window, cx| {
                    view.active = page_id.to_owned();
                    view.modified = false;
                    if !view.query.is_empty() {
                        view.query.clear();
                        view.search.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    cx.notify();
                }));
            if selected {
                button = button.bg(tokens.accent_soft);
            }
            pages = pages.child(if narrow { button } else { button.w_full() });
        }
        let mut search = div()
            .id("settings-top")
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    field(&self.search, t!("settings.search-label"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .with_size(px(14.))
                                .text_color(tokens.ink_muted),
                        )
                        .id("settings-search")
                        .w_full()
                        .h(px(32.)),
                ),
            );
        if !self.query.is_empty() {
            search = search.child(
                icon_button("settings-search-clear", IconName::Close, t!("settings.clear-search")).on_click(
                    cx.listener(|view: &mut Self, _, window, cx| {
                        view.query.clear();
                        view.search.update(cx, |state, cx| state.set_value("", window, cx));
                        cx.notify();
                    }),
                ),
            );
        }
        let sidebar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .px(px(14.))
            .pb_3()
            .gap_2()
            .bg(tokens.surface);
        let sidebar = if narrow {
            sidebar.w_full().pt_3()
        } else {
            sidebar.w(px(230.)).pt(px(23.)).child(
                div()
                    .px_2()
                    .pb_2()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("shell.page-settings"))),
            )
        }
        .child(search)
        .child(pages);
        let mut content = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(884.))
            .mx_auto()
            .gap_5()
            .pb_6();
        if sections.is_empty() {
            let modified_empty = self.modified && query.is_empty();
            content = content.child(div().h(px(260.)).child(empty_state(
                IconName::Search,
                if modified_empty {
                    t!("settings.modified-empty")
                } else {
                    t!("settings.search-empty-title")
                },
                if modified_empty {
                    t!("settings.modified-empty-help")
                } else {
                    t!("settings.search-empty-help")
                },
            )));
        } else {
            for section in &sections {
                let mut block = div()
                    .id(format!("settings-section-{}", section.page.id))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(if filtering { 18. } else { 23. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(t!(section.page.title))),
                    );
                let mut rows = section.rows.iter().peekable();
                while let Some(row) = rows.next() {
                    let group = if filtering {
                        None
                    } else {
                        group_title(section.page, row)
                    };
                    let mut surface = div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .bg(tokens.surface)
                        .rounded(px(10.))
                        .border_1()
                        .border_color(tokens.border)
                        .px(px(if narrow { 14. } else { 18. }));
                    surface = surface.child(self.row_element(row, settings.as_ref(), stacked, cx));
                    while let Some(next) = rows.next_if(|r| filtering || group_title(section.page, r) == group) {
                        surface = surface
                            .child(div().h(px(1.)).w_full().bg(tokens.ink.opacity(0.08)))
                            .child(self.row_element(next, settings.as_ref(), stacked, cx));
                    }
                    let mut section_box = div().flex().flex_col().gap_2();
                    if let Some(key) = group {
                        section_box = section_box.child(
                            div()
                                .pt_1()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tokens.ink_muted)
                                .child(text!(id = key, t!(key))),
                        );
                    }
                    block = block.child(section_box.child(surface));
                }
                if !section.widgets.is_empty() {
                    block = block.child(
                        div()
                            .flex()
                            .flex_col()
                            .bg(tokens.surface)
                            .rounded(px(10.))
                            .px_4()
                            .children(section.widgets.iter().map(|w| widget_row(w, settings.as_ref(), tokens))),
                    );
                }
                content = content.child(block);
            }
        }

        let body = div().size_full().flex().bg(tokens.background).text_color(tokens.ink);
        let body = if narrow { body.flex_col() } else { body };
        let content_id = if self.modified {
            "modified"
        } else if query.is_empty() {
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
                .pt(px(if narrow { 16. } else { 20. }))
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

fn group_title(page: &PageData, row: &RowData) -> Option<&'static str> {
    if page.id == "desktop" {
        return Some(match row.label {
            "mini.id" | "settings.scrobble.discord-label" => "settings.group-discord",
            "mini.l2d-dir" => "settings.group-characters",
            _ => "settings.group-window",
        });
    }
    use SettingKey::*;
    Some(match &row.control {
        RowControl::Key(PlaybackQualityWifi | PlaybackQualityMetered) => "settings.group-streaming",
        RowControl::Key(PlaybackAutoplay | PlaybackAutomix | PlaybackSeekStep | ShuffleRules) => "settings.group-queue",
        RowControl::Key(LibraryAnalysis | DesktopCloseAction) => "settings.group-library",
        RowControl::Key(DownloadsQuality | DownloadsFolder | DownloadsMetered) => "settings.group-downloads",
        RowControl::Key(CacheLimitBytes) => "settings.group-cache",
        RowControl::Key(LyricsTranslateAlways | LyricsTranslateTo) => "settings.group-translation",
        RowControl::Key(LyricsLayers) => "settings.group-display",
        RowControl::Key(ThemeMode | ThemeAccent | ThemeContrast) => "settings.group-theme",
        RowControl::Key(ThemeReduceMotion | AppLanguage) => "settings.group-interface",
        RowControl::Key(PrivacyOfflineOnly) => "settings.group-network",
        RowControl::Key(LyricsOnline | CoversOnline | ScrobbleListenbrainz | ScrobbleLastfm) => {
            "settings.group-services"
        }
        RowControl::Key(ArtZerochanUser | LyricsTranslateService) => "settings.group-access",
        _ => match row.label {
            "settings.appearance.home-label" => "settings.group-theme",
            "settings.privacy.sources-label" => "settings.group-network",
            "settings.privacy.relay-label" | "settings.privacy.assets-label" => "settings.group-access",
            _ => return None,
        },
    })
}

fn row_matches(page: &PageData, row: &RowData, query: &str) -> bool {
    let mut haystack = t!(page.title).to_lowercase();
    for key in [Some(row.label), Some(row.help), group_title(page, row)]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
    {
        haystack.push(' ');
        haystack.push_str(&t!(key).to_lowercase());
    }
    if let RowControl::Key(key) = &row.control {
        haystack.push(' ');
        haystack.push_str(&key.to_string().to_lowercase());
    }
    query.split_whitespace().all(|word| haystack.contains(word))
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
