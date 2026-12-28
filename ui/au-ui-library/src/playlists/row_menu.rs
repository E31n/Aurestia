//! A playlist context menu targets the entire selected range, including unloaded pages.
use std::rc::Rc;

use au_contracts::engine::Spot;
use au_ui_kit::controls::{IconName, PopupMenu, menu_choice, menu_item, popup_menu};
use au_ui_kit::t;
use au_ui_kit::track_list::Menu;
use gpui_kit::{Context, Entity, Window};

use super::detail::PlaylistView;

fn unavailable(menu: PopupMenu, window: &Window) -> PopupMenu {
    popup_menu(menu, window).item(menu_choice(t!("playlists.load-failed")).disabled(true))
}

pub(super) fn build(
    owner: &Entity<PlaylistView>,
    spot: Spot,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let view = owner.read(cx);
    let Some(item) = view
        .item_at_index(spot.index)
        .filter(|item| item.track.id == spot.track)
    else {
        return unavailable(menu, window);
    };
    let spots = view.row_spots(spot);
    let (Some(first), Some(last)) = (spots.first(), spots.last()) else {
        if view.failed || view.in_flight.is_empty() {
            return unavailable(menu, window);
        }
        // Shift selection already requested the missing pages. Observe that
        // work instead of fetching again, and never act on a partial group.
        let generation = view.generation;
        let selected = view.selected.clone();
        let mut finished = false;
        cx.observe_in(owner, window, move |popup, owner, window, cx| {
            if finished {
                return;
            }
            let view = owner.read(cx);
            let stale = view.generation != generation || view.selected != selected;
            if !stale && !view.failed && !view.in_flight.is_empty() && view.selected_spots().is_empty() {
                return;
            }
            finished = true;
            popup.rebuild(window, cx, |menu, window, cx| {
                if stale {
                    unavailable(menu, window)
                } else {
                    build(&owner, spot, menu, window, cx)
                }
            });
        })
        .detach();
        return popup_menu(menu, window).item(menu_choice(t!("kit.menu.loading")).disabled(true));
    };
    let manual = view.manual();
    let can_reorder = manual && view.sort.is_none();
    let total = view.total.unwrap_or(0) as usize;
    let ids = spots.iter().map(|spot| spot.track).collect();
    // A later metadata rebuild would discard the playlist commands below.
    let menu = Menu::for_selection(ids, &item.track, &view.ui).apply(menu, window, cx);
    if !manual {
        return menu;
    }
    let menu = menu.separator();
    let remove = Rc::clone(&spots);
    let target = owner.clone();
    let mut menu = menu.item(menu_item(t!("playlists.remove"), IconName::Minus, move |_, cx| {
        target.update(cx, |view, cx| view.remove_spots(remove.to_vec(), cx));
    }));
    if can_reorder && first.index > 0 {
        let target = owner.clone();
        let up = Rc::clone(&spots);
        menu = menu.item(menu_item(t!("playlists.move-up"), IconName::ArrowUp, move |_, cx| {
            target.update(cx, |view, cx| view.move_spots(&up, true, cx));
        }));
    }
    if can_reorder && (last.index as usize + 1) < total {
        let target = owner.clone();
        menu = menu.item(menu_item(
            t!("playlists.move-down"),
            IconName::ArrowDown,
            move |_, cx| {
                target.update(cx, |view, cx| view.move_spots(&spots, false, cx));
            },
        ));
    }
    menu
}
