//! The Settings screen: pages on the left, plain rows on the right, search on top.

use std::collections::BTreeMap;

use au_contracts::engine::SettingKey;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::field_state;
use au_ui_kit::motion::{Category, Preset, Reveal};
use au_ui_kit::{Control, Registry, Tokens, UiCx, ViewFactory, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

mod navigation;
mod rows;

use super::controls::KeyControl;
use super::format::is_changed;
use super::privacy::{PrivacyWidget, privacy_widgets, widget_matches};

enum RowControl {
    Key(SettingKey),
    Custom(ViewFactory),
}

struct RowData {
    label: &'static str,
    help: &'static str,
    control: RowControl,
}

impl RowData {
    fn font_key(&self) -> Option<SettingKey> {
        match self.label {
            "settings.appearance.font-label" => Some(super::fonts::key()),
            "settings.appearance.font-size-label" => Some(super::fonts::size::key()),
            _ => None,
        }
    }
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
    reveal: Reveal,
    modified: bool,
    scroll: ScrollHandle,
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
        if super::dictionaries::available(cx)
            && let Some(page) = pages.iter_mut().find(|page| page.id == "lyrics")
        {
            page.rows.push(RowData {
                label: "settings.dictionary-label",
                help: "settings.dictionary-help",
                control: RowControl::Custom(|_, _, _, cx| cx.new(|_| super::dictionaries::Control).into()),
            });
        }
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        if super::backup::database_available(cx)
            && let Some(page) = pages.iter_mut().find(|page| page.id == "downloads")
        {
            page.rows.push(RowData {
                label: "settings.storage.database-label",
                help: "settings.storage.database-help",
                control: RowControl::Custom(super::backup::database),
            });
        }
        #[cfg(not(any(target_family = "wasm", target_os = "android")))]
        if super::location::available(cx)
            && let Some(page) = pages.iter_mut().find(|page| page.id == "downloads")
        {
            page.rows.push(RowData {
                label: "settings.storage.location-label",
                help: "settings.storage.location-help",
                control: RowControl::Custom(super::location::row),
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
                        view.scroll.set_offset(Default::default());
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
                reveal: Reveal::default(),
                modified: false,
                scroll: ScrollHandle::default(),
                _search: search_events,
            }
        })
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let settings = self.ui.engine.slices().settings.borrow().clone();
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        let query = self.query.trim().to_lowercase();
        let filtering = self.modified || !query.is_empty();
        let left = self.reveal.remaining(
            "settings-section",
            Preset::Smooth,
            !filtering && Category::Navigation.enabled(cx),
            window,
            cx,
        );
        let changed = |row: &RowData| match &row.control {
            RowControl::Key(key) => {
                (settings.values.contains_key(key) || super::is_color_style(key)) && is_changed(key, &settings)
            }
            RowControl::Custom(_) => row.font_key().is_some_and(|key| settings.values.contains_key(&key)),
        };
        let count = self
            .pages
            .iter()
            .flat_map(|page| &page.rows)
            .filter(|row| changed(row))
            .count();
        let width = f32::from(window.viewport_size().width);
        let narrow = width < 1000.0;
        // Reserve room for the app rail and the section list before laying out a row.
        let rail = if width < 720.0 {
            0.0
        } else if width < 1100.0 {
            56.0
        } else {
            220.0
        };
        let gutters = if narrow { 60. } else { navigation::SIDEBAR + 100. };
        // Keep the slider in the same column throughout a font-size drag.
        let stacked = width - rail - gutters < 550.;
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

        let sidebar = self.navigation(narrow, filtering, count, cx);
        let content = self
            .sections(&sections, settings.as_ref(), narrow, stacked, filtering, cx)
            .relative()
            .top(px(7.0 * left))
            .opacity(1.0 - 0.35 * left);

        let body = div().size_full().flex().bg(tokens.background).text_color(tokens.ink);
        let body = if narrow { body.flex_col() } else { body };
        let scroller = div()
            .id("settings-content")
            .size_full()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .px(px(if narrow { 14. } else { 28. }))
            .pt(px(if narrow { 18. } else { 28. }))
            .child(content);
        body.child(sidebar).child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(scroller)
                .vertical_scrollbar(&self.scroll),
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
        RowControl::Key(Ui(name)) if name == super::SIDEBAR_DETAILS => "settings.group-interface",
        RowControl::Key(Ui(name)) if name == au_contracts::engine::SettingsSlice::DATA_SAVER => {
            "settings.group-streaming"
        }
        RowControl::Key(PlaybackQualityWifi | PlaybackQualityMetered) => "settings.group-streaming",
        RowControl::Key(PlaybackAutoplay | PlaybackAutomix | PlaybackSeekStep | ShuffleRules) => "settings.group-queue",
        RowControl::Key(LibraryAnalysis | DesktopCloseAction) => "settings.group-library",
        RowControl::Key(Ui(name)) if name == au_contracts::engine::SettingsSlice::LIGHTWEIGHT_TRAY => {
            "settings.group-library"
        }
        RowControl::Key(DownloadsQuality | DownloadsFolder | DownloadsMetered) => "settings.group-downloads",
        RowControl::Key(Ui(name)) if name == au_contracts::engine::SettingsSlice::SONG_MEMORY => "settings.group-cache",
        RowControl::Key(CacheLimitBytes) => "settings.group-cache",
        RowControl::Key(Ui(name)) if name == au_ui_kit::cover::MEMORY_SETTING => "settings.group-artwork",
        RowControl::Key(LyricsTranslateAlways | LyricsTranslateTo) => "settings.group-translation",
        RowControl::Key(Ui(name)) if name == au_contracts::engine::SettingsSlice::PREFER_ONLINE_LYRICS => {
            "settings.group-services"
        }
        RowControl::Key(LyricsLayers) => "settings.group-display",
        RowControl::Key(ThemeMode | ThemeAccent | ThemeContrast) => "settings.group-theme",
        RowControl::Key(Ui(name)) if name == au_ui_kit::backdrop::BLUR_SETTING => "settings.group-theme",
        RowControl::Key(Ui(name)) if name == super::VISUAL_GRADIENT || name == super::COLOR_STYLE => {
            "settings.group-theme"
        }
        RowControl::Key(AppLanguage) => "settings.group-interface",
        RowControl::Key(PrivacyOfflineOnly) => "settings.group-network",
        RowControl::Key(LyricsOnline | CoversOnline) => "settings.group-services",
        RowControl::Key(ArtZerochanUser | LyricsTranslateService) => "settings.group-access",
        _ => match row.label {
            "settings.appearance.font-label" | "settings.appearance.font-size-label" => "settings.group-interface",
            "settings.storage.clear-label" => "settings.group-cache",
            "settings.storage.backup-label" | "settings.storage.database-label" => "settings.group-backups",
            "settings.storage.location-label" => "settings.group-location",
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
        if super::is_color_style(key) {
            for style in super::ColorStyle::ALL {
                haystack.push(' ');
                haystack.push_str(&super::format::style_label(style).to_lowercase());
            }
        }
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
