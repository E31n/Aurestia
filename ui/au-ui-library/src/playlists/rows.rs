//! The rows of a playlist: drawing them and their drop places.

use std::ops::Range;
use std::rc::Rc;

use au_contracts::engine::{Intent, PlaylistIntent, Spot};
use au_contracts::ids::TrackId;
use au_ui_kit::controls::{ContextMenuExt as _, IconName, PopupMenu, menu_item, skeleton};
use au_ui_kit::cover::cover;
use au_ui_kit::track_list::{DragTracks, track_menu};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{Icon, Sizable as _, ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
    px, text,
};

use crate::tracks::ui::{SONG_ROW_HEIGHT as ROW_HEIGHT, artists_line, format_duration_ms};

use super::detail::PlaylistView;
use super::drag::{PlaylistDrag, PlaylistDragPreview};
use super::logic::{PAGE_SIZE, PItem};

pub(super) fn loading_rows() -> AnyElement {
    v_flex()
        .w_full()
        .gap_2()
        .p(px(8.0))
        .children((0..8).map(|_| {
            h_flex()
                .w_full()
                .h(px(ROW_HEIGHT))
                .items_center()
                .gap_3()
                .child(skeleton(px(36.0), px(36.0)))
                .child(
                    v_flex()
                        .gap_1()
                        .child(skeleton(px(180.0), px(10.0)))
                        .child(skeleton(px(120.0), px(8.0))),
                )
        }))
        .into_any_element()
}

fn skeleton_row() -> AnyElement {
    h_flex()
        .w_full()
        .h(px(ROW_HEIGHT))
        .items_center()
        .gap_3()
        .px(px(8.0))
        .child(skeleton(px(36.0), px(36.0)))
        .child(
            v_flex()
                .gap_1()
                .child(skeleton(px(180.0), px(10.0)))
                .child(skeleton(px(120.0), px(8.0))),
        )
        .into_any_element()
}

impl PlaylistView {
    pub(super) fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if self.sort.is_none() {
            self.ensure_pages(&range, cx);
        }
        let tokens = *Tokens::get(cx);
        let total = self.total.unwrap_or(0) as usize;
        // A uniform list may separately measure its first row.
        if range.len() > 1 {
            self.focus.retain(|row, _| range.contains(row));
        }
        let mut out = Vec::with_capacity(range.len());
        for index in range {
            let spot = self.sorted.get(index).copied().unwrap_or(index as u32);
            if index >= total {
                out.push(end_drop_row(total, &tokens, cx));
            } else if let Some(item) = self.item_at_index(spot).cloned() {
                out.push(self.track_row(index, item, &tokens, window, cx));
            } else {
                out.push(skeleton_row());
            }
        }
        out
    }

    fn ensure_pages(&mut self, range: &Range<usize>, cx: &mut Context<Self>) {
        let total = self.total.unwrap_or(0) as usize;
        if total == 0 || range.is_empty() {
            return;
        }
        let end = range.end.min(total);
        if range.start >= end {
            return;
        }
        let size = PAGE_SIZE as usize;
        let first = (range.start / size) as u32;
        let last = ((end - 1) / size) as u32;
        // Keep the cover, nearby pages and any selection. A separate
        // measurement of row zero must not evict the visible songs.
        if range.len() > 1 {
            let nearby = first.saturating_sub(1)..=last + 1;
            self.pages
                .retain(|&page, _| page == 0 || nearby.contains(&page) || Self::page_selected(&self.selected, page));
        }
        let generation = self.generation;
        for page in first..=last {
            self.request_page(page, generation, cx);
        }
    }

    fn track_row(
        &mut self,
        row_index: usize,
        item: PItem,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let manual = self.manual();
        let can_reorder = manual && self.sort.is_none();
        let total = self.total.unwrap_or(0) as usize;
        let spot_index = item.index;
        let track_id = item.track.id;
        let selected = self.selected.contains(&spot_index);
        let focus = self.focus.entry(row_index).or_insert_with(|| cx.focus_handle()).clone();
        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let playlist_id = self.id;

        let artists = artists_line(&item.track.artists);
        let source = match &self.playlist {
            crate::tracks::ui::Load::Ready(playlist)
                if self.sources.as_deref().is_none_or(|ids| match ids {
                    [id] => playlist.source.is_some_and(|source| source != *id),
                    _ => true,
                }) =>
            {
                Some(super::sources::song_source(&self.ui, playlist.source, &item.track))
            }
            _ => None,
        };
        let title = item.track.title;
        let duration = format_duration_ms(u64::from(item.track.duration_ms));
        let cover_id = item.track.cover;
        let mut label = if artists.is_empty() {
            format!("{title} — {duration}")
        } else {
            format!("{title} — {artists}, {duration}")
        };

        if let Some(name) = &source {
            label.push_str(&format!(", {}", t!("playlists.song-source", name = name.to_string())));
        }
        let drag_spots: Rc<[Spot]> = if selected {
            self.selected_spots()
        } else {
            Rc::from([Spot {
                index: spot_index,
                track: track_id,
            }])
        };

        let click = cx.listener(
            move |view: &mut PlaylistView, event: &ClickEvent, window: &mut Window, cx: &mut Context<PlaylistView>| {
                window.focus(&click_focus, cx);
                if crate::page::activates_row(event) {
                    view.play_song(row_index);
                } else {
                    view.click_select(spot_index, window, cx);
                }
                cx.notify();
            },
        );
        let key_remove = Rc::clone(&drag_spots);
        let key_down = cx.listener(
            move |view: &mut PlaylistView,
                  event: &KeyDownEvent,
                  window: &mut Window,
                  cx: &mut Context<PlaylistView>| {
                let key = event.keystroke.key.as_str();
                let mods = event.keystroke.modifiers;
                if can_reorder && mods.alt && !mods.shift && !mods.control && !mods.platform {
                    let moved = match key {
                        "up" => {
                            view.move_selection(true, cx);
                            true
                        }
                        "down" => {
                            view.move_selection(false, cx);
                            true
                        }
                        _ => false,
                    };
                    if moved {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                    return;
                }
                if event.is_held {
                    return;
                }
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" {
                    view.play_song(row_index);
                    window.prevent_default();
                    cx.stop_propagation();
                } else if space {
                    view.click_select(spot_index, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                } else if manual && (key == "delete" || key == "backspace") {
                    view.remove_spots(key_remove.to_vec(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            },
        );

        let menu_ui = self.ui.clone();
        let menu_engine = self.ui.engine.clone();
        let menu_remove = Rc::clone(&drag_spots);
        let can_up = can_reorder && spot_index > 0;
        let can_down = can_reorder && (spot_index as usize + 1) < total;
        let context_menu = move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
            if menu_remove.is_empty() {
                return menu;
            }
            let ids: Vec<TrackId> = menu_remove.iter().map(|spot| spot.track).collect();
            let menu = track_menu(ids, &menu_ui).apply(menu, window, cx);
            if !manual {
                return menu;
            }
            let menu = menu.separator();
            let engine_remove = menu_engine.clone();
            let spots = Rc::clone(&menu_remove);
            let mut menu = menu.item(menu_item(t!("playlists.remove"), IconName::Minus, move |_, _| {
                engine_remove.dispatch(Intent::Playlist(PlaylistIntent::Remove {
                    id: playlist_id,
                    spots: spots.to_vec(),
                }));
            }));
            if can_up {
                let engine_up = menu_engine.clone();
                let spot = Spot {
                    index: spot_index,
                    track: track_id,
                };
                menu = menu.item(menu_item(t!("playlists.move-up"), IconName::ArrowUp, move |_, _| {
                    engine_up.dispatch(Intent::Playlist(PlaylistIntent::Move {
                        id: playlist_id,
                        from: spot,
                        to: spot_index.saturating_sub(1),
                    }));
                }));
            }
            if can_down {
                let engine_down = menu_engine.clone();
                let spot = Spot {
                    index: spot_index,
                    track: track_id,
                };
                menu = menu.item(menu_item(
                    t!("playlists.move-down"),
                    IconName::ArrowDown,
                    move |_, _| {
                        engine_down.dispatch(Intent::Playlist(PlaylistIntent::Move {
                            id: playlist_id,
                            from: spot,
                            to: spot_index + 1,
                        }));
                    },
                ));
            }
            menu
        };

        let mut row = div()
            .id(("playlist-row", row_index))
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(SharedString::from(label))
            .aria_selected(selected)
            .track_focus(&focus)
            .tab_index(0)
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap(px(if crate::page::narrow(window) { 8. } else { 12. }))
            .px(px(12.))
            .rounded(px(8.));
        row = if selected {
            row.bg(tokens.accent.opacity(0.18))
        } else {
            row.hover(|style| style.bg(tokens.hover))
        };
        if can_reorder {
            row = row.child(
                Icon::new(IconName::GripVertical)
                    .with_size(px(16.0))
                    .text_color(tokens.ink_subtle),
            );
        }
        let mut lines = v_flex().flex_1().min_w_0().gap(px(2.)).child(
            div().truncate().line_height(px(18.)).text_size(px(14.0)).child(text!(
                id = ElementId::NamedInteger("playlist-row-title".into(), row_index as u64),
                title
            )),
        );
        if !artists.is_empty() {
            lines = lines.child(
                div()
                    .truncate()
                    .line_height(px(16.))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(
                        id = ElementId::NamedInteger("playlist-row-artists".into(), row_index as u64),
                        SharedString::from(artists)
                    )),
            );
        }
        row = row
            .child(
                div()
                    .w(px(28.0))
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_subtle)
                    .child(text!(
                        id = ElementId::NamedInteger("playlist-row-number".into(), row_index as u64),
                        (spot_index + 1).to_string()
                    )),
            )
            .child(cover(cover_id, px(36.0)))
            .child(lines)
            .children(source.map(|name| {
                let width = (window.viewport_size().width.as_f32() * 0.16).clamp(60., 180.);
                let full = name.clone();
                div()
                    .id(("playlist-song-source", row_index))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(window, cx)
                    })
                    .test_support()
                    .w(px(width))
                    .flex_shrink_0()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .truncate()
                            .rounded(px(6.))
                            .px(px(8.))
                            .py(px(4.))
                            .bg(tokens.pressable(0.07))
                            .text_color(tokens.ink_muted)
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(text!(id = ("playlist-source-text", row_index), name)),
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .justify_end()
                    .w(px(48.0))
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(
                        id = ElementId::NamedInteger("playlist-row-duration".into(), row_index as u64),
                        duration
                    )),
            )
            .on_click(click)
            .on_key_down(key_down);
        if manual {
            row = row.on_drop(cx.listener(|view, drag: &DragTracks, window, cx| view.drop_tracks(drag, window, cx)));
        }
        if can_reorder {
            let payload = PlaylistDrag {
                id: playlist_id,
                spots: drag_spots,
            };
            row = row
                .on_drag(payload, move |drag: &PlaylistDrag, _, _, cx| {
                    let count = drag.spots.len();
                    cx.new(move |_| PlaylistDragPreview { count })
                })
                .on_drop(cx.listener(move |view, drag: &PlaylistDrag, _, cx| view.drop_reorder(drag, row_index, cx)));
            let accent_soft = tokens.accent_soft;
            let strip = div()
                .id(("playlist-drop", row_index))
                .test_support()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(12.0))
                .rounded(px(2.0))
                .drag_over::<PlaylistDrag>(move |style, _, _, _| style.bg(accent_soft))
                .on_drop(cx.listener(move |view, drag: &PlaylistDrag, _, cx| view.drop_reorder(drag, row_index, cx)))
                .on_drop(cx.listener(|view, drag: &DragTracks, window, cx| view.drop_tracks(drag, window, cx)));
            row = row.child(strip);
        }
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.context_menu(context_menu).into_any_element()
    }
}

fn end_drop_row(total: usize, tokens: &Tokens, cx: &mut Context<PlaylistView>) -> AnyElement {
    let accent_soft = tokens.accent_soft;
    div()
        .id(("playlist-drop", total))
        .test_support()
        .relative()
        .h(px(ROW_HEIGHT))
        .w_full()
        .rounded(px(6.0))
        .drag_over::<PlaylistDrag>(move |style, _, _, _| style.bg(accent_soft))
        .on_drop(cx.listener(move |view, drag: &PlaylistDrag, _, cx| view.drop_reorder(drag, total, cx)))
        .on_drop(cx.listener(|view, drag: &DragTracks, window, cx| view.drop_tracks(drag, window, cx)))
        .into_any_element()
}
