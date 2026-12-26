//! Filter button and track-list key naming for the Songs page.

use au_contracts::engine::TrackFilter;
use au_contracts::ids::SourceId;
use au_ui_kit::controls::{DropdownMenu as _, PopupMenu, menu_choice, popup_menu};
use au_ui_kit::{UiCx, t};
use gpui_kit::component::Side;
use gpui_kit::{Anchor, App, IntoElement, SharedString, WeakEntity};

use super::TracksView;
use crate::tracks::ui::{enabled_sources, tool_button};

/// `TrackList` keeps its songs under this name, so each filter needs its own. The columns are the same for all.
pub(super) fn source_name(filter: &TrackFilter) -> String {
    match filter {
        TrackFilter::All => "tracks".to_owned(),
        TrackFilter::Liked => "tracks-liked".to_owned(),
        TrackFilter::Source(id) => format!("tracks-source-{}", id.0),
        _ => "tracks".to_owned(),
    }
}

fn filter_label(filter: &TrackFilter, sources: &[(SourceId, String)]) -> SharedString {
    match filter {
        TrackFilter::All => t!("library.songs-filter-all"),
        TrackFilter::Liked => t!("library.songs-filter-liked"),
        TrackFilter::Source(id) => sources
            .iter()
            .find(|(source_id, _)| source_id == id)
            .map(|(_, name)| SharedString::from(name.clone()))
            .unwrap_or_else(|| t!("library.songs-filter-source")),
        _ => t!("library.songs-filter-all"),
    }
}

pub(super) fn tracks_filter_button(
    ui: &UiCx,
    filter: &TrackFilter,
    weak: WeakEntity<TracksView>,
    cx: &App,
) -> impl IntoElement {
    let sources = enabled_sources(ui);
    let active = *filter != TrackFilter::All;
    let current = filter.clone();
    let menu_sources = sources.clone();
    tool_button(
        "tracks-filter",
        filter_label(filter, &sources),
        t!("library.filter-songs-label"),
        active,
        cx,
    )
    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
        let menu = popup_menu(menu, window);
        populate_filter_menu(menu, &current, &menu_sources, weak.clone())
    })
}

fn populate_filter_menu(
    menu: PopupMenu,
    current: &TrackFilter,
    sources: &[(SourceId, String)],
    weak: WeakEntity<TracksView>,
) -> PopupMenu {
    let all_weak = weak.clone();
    let liked_weak = weak.clone();
    let mut menu = menu
        .check_side(Side::Right)
        .item(
            menu_choice(t!("library.songs-filter-all"))
                .checked(*current == TrackFilter::All)
                .on_click(move |_, _, cx| {
                    let _ = all_weak.update(cx, |view, cx| view.set_filter(TrackFilter::All, cx));
                }),
        )
        .item(
            menu_choice(t!("library.songs-filter-liked"))
                .checked(*current == TrackFilter::Liked)
                .on_click(move |_, _, cx| {
                    let _ = liked_weak.update(cx, |view, cx| view.set_filter(TrackFilter::Liked, cx));
                }),
        );
    if sources.len() > 1 {
        menu = menu.separator();
        for (id, name) in sources {
            let source_id = *id;
            let weak = weak.clone();
            menu = menu.item(
                menu_choice(name.clone())
                    .checked(*current == TrackFilter::Source(source_id))
                    .on_click(move |_, _, cx| {
                        let _ = weak.update(cx, |view, cx| view.set_filter(TrackFilter::Source(source_id), cx));
                    }),
            );
        }
    }
    menu
}
