//! Saved view preferences and quiet header tools for the Albums page.

use au_contracts::engine::{AlbumFilter, AlbumSort, AlbumSortKey, Intent, SettingKey, SettingsIntent};
use au_contracts::ids::SourceId;
use au_ui_kit::controls::{
    DropdownMenu as _, IconName, IconSized as _, PopupMenu, icon_button, menu_choice, popup_menu,
};
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{Side, h_flex};
use gpui_kit::{Anchor, App, IntoElement, ParentElement as _, SharedString, Styled as _, WeakEntity, px};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::view::AlbumsView;
use crate::tracks::ui::{enabled_sources, tool_button};

pub(super) const PREFS_KEY: &str = "albums-view";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum AlbumsLayout {
    #[default]
    Grid,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct AlbumsPrefs {
    pub sort: AlbumSort,
    pub filter: AlbumFilter,
    pub layout: AlbumsLayout,
}

impl Default for AlbumsPrefs {
    fn default() -> Self {
        Self {
            sort: AlbumSort::default(),
            filter: AlbumFilter::All,
            layout: AlbumsLayout::Grid,
        }
    }
}

/// Reads saved prefs field by field so one broken value never discards the rest.
pub(super) fn load_prefs(ui: &UiCx) -> AlbumsPrefs {
    let settings = ui.engine.slices().settings.borrow();
    let Some(value) = settings.ui::<Value>(PREFS_KEY) else {
        return AlbumsPrefs::default();
    };
    let Some(map) = value.as_object() else {
        return AlbumsPrefs::default();
    };
    let sort = map
        .get("sort")
        .and_then(|value| serde_json::from_value::<AlbumSort>(value.clone()).ok())
        .unwrap_or_default();
    let filter = map
        .get("filter")
        .and_then(|value| serde_json::from_value::<AlbumFilter>(value.clone()).ok())
        .filter(|filter| {
            matches!(
                filter,
                AlbumFilter::All | AlbumFilter::Compilations | AlbumFilter::Source(_)
            )
        })
        .unwrap_or(AlbumFilter::All);
    let layout = map
        .get("layout")
        .and_then(|value| serde_json::from_value::<AlbumsLayout>(value.clone()).ok())
        .unwrap_or_default();
    AlbumsPrefs { sort, filter, layout }
}

pub(super) fn save_prefs(ui: &UiCx, prefs: &AlbumsPrefs) {
    if let Ok(value) = serde_json::to_value(prefs) {
        ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(PREFS_KEY.to_owned()),
            value,
        }));
    }
}

pub(super) fn default_descending(key: AlbumSortKey) -> bool {
    matches!(key, AlbumSortKey::Year | AlbumSortKey::Added)
}

fn sort_label(sort: AlbumSort) -> SharedString {
    match sort.by {
        AlbumSortKey::Artist => t!("library.albums-sort-artist"),
        AlbumSortKey::Year => t!("library.albums-sort-year"),
        AlbumSortKey::Added => {
            if sort.descending {
                t!("library.albums-sort-added-newest")
            } else {
                t!("library.albums-sort-added-oldest")
            }
        }
        _ => t!("library.albums-sort-title"),
    }
}

fn filter_label(filter: &AlbumFilter, sources: &[(SourceId, String)]) -> SharedString {
    match filter {
        AlbumFilter::All => t!("library.albums-filter-all"),
        AlbumFilter::Compilations => t!("library.albums-filter-compilations"),
        AlbumFilter::Source(id) => sources
            .iter()
            .find(|(source_id, _)| source_id == id)
            .map(|(_, name)| SharedString::from(name.clone()))
            .unwrap_or_else(|| t!("library.albums-filter-source")),
        _ => t!("library.albums-filter-all"),
    }
}

pub(super) fn albums_tools(ui: &UiCx, prefs: &AlbumsPrefs, weak: WeakEntity<AlbumsView>, cx: &App) -> impl IntoElement {
    let sources = enabled_sources(ui);
    let sort_active = prefs.sort != AlbumSort::default();
    let filter_active = prefs.filter != AlbumFilter::All;
    let sort_icon = if prefs.sort.descending {
        IconName::SortFromTopToBottom
    } else {
        IconName::SortFromBottomToTop
    };

    let sort_weak = weak.clone();
    let sort = prefs.sort;
    let sort_btn = tool_button(
        "albums-sort",
        sort_label(sort),
        t!("library.sort-albums-label"),
        sort_active,
        cx,
    )
    .icon(sort_icon)
    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
        let menu = popup_menu(menu, window);
        populate_sort_menu(menu, sort, sort_weak.clone())
    });

    let filter_weak = weak.clone();
    let filter = prefs.filter.clone();
    let filter_sources = sources.clone();
    let filter_btn = tool_button(
        "albums-filter",
        filter_label(&filter, &sources),
        t!("library.filter-albums-label"),
        filter_active,
        cx,
    )
    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
        let menu = popup_menu(menu, window);
        populate_filter_menu(menu, &filter, &filter_sources, filter_weak.clone())
    });

    let switch = layout_switch(prefs.layout, weak, cx);

    h_flex()
        .max_w_full()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(sort_btn)
        .child(filter_btn)
        .child(switch)
}

fn populate_sort_menu(menu: PopupMenu, current: AlbumSort, weak: WeakEntity<AlbumsView>) -> PopupMenu {
    let orders = [
        (AlbumSortKey::Title, t!("library.albums-sort-title")),
        (AlbumSortKey::Artist, t!("library.albums-sort-artist")),
        (AlbumSortKey::Year, t!("library.albums-sort-year")),
        (AlbumSortKey::Added, t!("library.albums-sort-added-newest")),
    ];
    let mut menu = menu.check_side(Side::Right);
    for (key, label) in orders {
        let weak = weak.clone();
        let next = AlbumSort {
            by: key,
            descending: default_descending(key),
        };
        menu = menu.item(menu_choice(label).checked(current.by == key).on_click(move |_, _, cx| {
            let _ = weak.update(cx, |view, cx| view.set_sort(next, cx));
        }));
    }
    let reversed = current.descending != default_descending(current.by);
    let reverse_sort = AlbumSort {
        by: current.by,
        descending: !current.descending,
    };
    menu.separator().item(
        menu_choice(t!("library.albums-sort-reverse"))
            .checked(reversed)
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |view, cx| view.set_sort(reverse_sort, cx));
            }),
    )
}

fn populate_filter_menu(
    menu: PopupMenu,
    current: &AlbumFilter,
    sources: &[(SourceId, String)],
    weak: WeakEntity<AlbumsView>,
) -> PopupMenu {
    let all_weak = weak.clone();
    let comp_weak = weak.clone();
    let mut menu = menu
        .check_side(Side::Right)
        .item(
            menu_choice(t!("library.albums-filter-all"))
                .checked(*current == AlbumFilter::All)
                .on_click(move |_, _, cx| {
                    let _ = all_weak.update(cx, |view, cx| view.set_filter(AlbumFilter::All, cx));
                }),
        )
        .item(
            menu_choice(t!("library.albums-filter-compilations"))
                .checked(*current == AlbumFilter::Compilations)
                .on_click(move |_, _, cx| {
                    let _ = comp_weak.update(cx, |view, cx| view.set_filter(AlbumFilter::Compilations, cx));
                }),
        );
    if sources.len() > 1 {
        menu = menu.separator();
        for (id, name) in sources {
            let source_id = *id;
            let weak = weak.clone();
            menu = menu.item(
                menu_choice(name.clone())
                    .checked(*current == AlbumFilter::Source(source_id))
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |view, cx| view.set_filter(AlbumFilter::Source(source_id), cx));
                    }),
            );
        }
    }
    menu
}

fn layout_switch(layout: AlbumsLayout, weak: WeakEntity<AlbumsView>, cx: &App) -> impl IntoElement {
    let tokens = *Tokens::get(cx);
    let make = |id: &'static str, icon: IconName, label: SharedString, target: AlbumsLayout| {
        let active = layout == target;
        let weak = weak.clone();
        let variant = if active {
            ButtonCustomVariant::new(cx)
                .foreground(tokens.ink)
                .hover_foreground(tokens.ink)
                .hover(tokens.pressable(0.11))
                .active(tokens.pressable(0.14))
        } else {
            ButtonCustomVariant::new(cx)
                .foreground(tokens.ink_muted)
                .hover_foreground(tokens.ink)
                .hover(tokens.pressable(0.07))
                .active(tokens.pressable(0.11))
        };
        let mut button = icon_button(id, icon, label)
            .custom(variant)
            .sized(px(32.0), px(18.0))
            .rounded(px(6.0))
            .toggled(active)
            .on_click(move |_, _, cx| {
                let _ = weak.update(cx, |view, cx| view.set_layout(target, cx));
            });
        if active {
            button = button.bg(tokens.pressable(0.09));
        }
        button
    };
    h_flex()
        .flex_shrink_0()
        .h(px(36.0))
        .p(px(2.0))
        .gap(px(2.0))
        .rounded(px(8.0))
        .bg(tokens.surface)
        .child(make(
            "albums-layout-grid",
            IconName::Grid2x2,
            t!("library.albums-layout-grid"),
            AlbumsLayout::Grid,
        ))
        .child(make(
            "albums-layout-list",
            IconName::LayoutList,
            t!("library.albums-layout-list"),
            AlbumsLayout::List,
        ))
}
