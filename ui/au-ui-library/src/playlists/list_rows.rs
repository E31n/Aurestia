//! Only the visible rows of cover cards are built.

use au_contracts::engine::{Intent, LibraryIntent, PlaylistIntent};
use au_contracts::model::Playlist;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ContextMenuExt as _, DropdownMenu as _, IconName, icon_button};
use au_ui_kit::track_list::DragTracks;
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px, text,
};

use crate::tracks::ui::{Load, format_duration_ms};

use super::common::{actions, heart_tile, source_label, sync_badge};
use super::list::PlaylistsView;

struct PlaylistTile<'a> {
    index: usize,
    name: &'a str,
    label: String,
    playlist: Option<&'a Playlist>,
    caption: AnyElement,
}

impl PlaylistsView {
    fn focus_index(&self, index: usize) -> usize {
        let count = match &self.playlists {
            Load::Ready(lists) => lists.len(),
            _ => 0,
        };
        index - self.pagination(count).range().start
    }

    fn artwork(&self, tile: &PlaylistTile<'_>, side: f32, tokens: &Tokens, cx: &Context<Self>) -> AnyElement {
        let index = tile.index;
        let focus = self.focus.get(self.focus_index(index)).clone();
        div()
            .id(("playlist-art", index))
            .test_support()
            .relative()
            .size(px(side))
            .flex_shrink_0()
            .child(match tile.playlist {
                Some(p) => self.artwork.picture(p, px(side)),
                None => heart_tile(px(side), tokens),
            })
            .children(self.selection.checkbox(
                ("playlist-check", index),
                tile.name,
                side,
                &focus,
                |view| &mut view.selection,
                cx,
            ))
            .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
                window.focus(&focus, cx);
                // Let the card's normal navigation handle a second plain click.
                if !view.selection.click_cover(index, event.modifiers(), cx) {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    pub(super) fn render_rows(
        &mut self,
        range: std::ops::Range<usize>,
        columns: usize,
        size: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        let Load::Ready(lists) = &self.playlists else {
            return Vec::new();
        };
        let page = self.pagination(lists.len()).range();
        range
            .map(|row| {
                let mut line = h_flex().items_start().w_full().gap(px(16.)).h(px(size + 128.));
                for index in page.start + row * columns..(page.start + (row + 1) * columns).min(page.end) {
                    line = line.child(if index == 0 {
                        self.liked_row(size, &tokens, window, cx)
                    } else {
                        self.playlist_row(index - 1, &lists[index - 1], size, &tokens, window, cx)
                    });
                }
                line.into_any_element()
            })
            .collect()
    }

    pub(super) fn liked_row(
        &self,
        size: f32,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = t!("playlists.liked-songs");
        let songs = self
            .liked_total
            .map(|count| t!("kit.songs", count = count))
            .unwrap_or_default();
        let label = format!("{name} — {songs}");
        let caption = v_flex()
            .gap_1()
            .w_full()
            .child(
                h_flex().h(px(32.)).w_full().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .child(text!(id = "liked-songs-name", name.clone())),
                ),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "liked-songs-meta", songs)),
            );
        self.tile(
            PlaylistTile {
                index: 0,
                name: &name,
                label,
                playlist: None,
                caption: caption.into_any_element(),
            },
            size,
            tokens,
            window,
            cx,
        )
    }

    fn tile(
        &self,
        tile: PlaylistTile<'_>,
        size: f32,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let art = self.artwork(&tile, (size - 16.).max(1.), tokens, cx);
        let PlaylistTile {
            index,
            label,
            playlist,
            caption,
            ..
        } = tile;
        let element_id: ElementId = if index == 0 {
            "liked-songs-row".into()
        } else {
            ("playlist-row", index - 1).into()
        };
        let id = playlist.map(|p| p.id);
        let accepts_drop = playlist.is_none_or(|p| p.rules.is_none());
        let route = Route {
            kind: RouteKind::Playlist,
            id: id.map(|id| id.0),
            text: None,
        };
        let nav = self.ui.nav.clone();
        let nav_key = nav.clone();
        let focus = self.focus.get(self.focus_index(index)).clone();
        let click_focus = focus.clone();
        let check_focus = focus.clone();

        let click_route = route.clone();
        let key_route = route;
        let selected = self.selection.contains(index);
        let (hover, watch_hover) = au_ui_kit::controls::hover_response(("playlist-hover", index).into(), window, cx);
        let highlight = self.selection.highlight(index, window, cx);
        let mut row = div()
            .id(element_id)
            .test_support()
            .relative()
            .role(Role::Button)
            .key_context("AuButton")
            .aria_label(label)
            .track_focus(&focus)
            .tab_index(0)
            .w(px(size))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .p(px(8.))
            .rounded(px(12.))
            .aria_selected(selected)
            .when(highlight > 0., |row| row.bg(tokens.accent_fill().opacity(highlight)))
            .on_hover(watch_hover)
            .when(!selected && highlight == 0., |row| row.bg(tokens.hover.opacity(hover)))
            .on_click(move |_: &ClickEvent, window, cx| {
                window.focus(&click_focus, cx);
                nav.go(click_route.clone(), cx);
            })
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                let handled = if space && event.keystroke.modifiers.secondary(cx) {
                    view.selection.toggle(index);
                    true
                } else if let Load::Ready(lists) = &view.playlists {
                    let page = view.pagination(lists.len());
                    view.selection.shortcut_in(event, page.range(), cx)
                } else {
                    false
                };
                if handled {
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if key == "enter" || space {
                    nav_key.go(key_route.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_drop(cx.listener(move |view, drag: &DragTracks, window, cx| {
                if accepts_drop {
                    drag.with_target(&view.ui, window, cx, move |what, ui, _, _| {
                        ui.engine.dispatch(match id {
                            Some(id) => Intent::Playlist(PlaylistIntent::Add { id, what }),
                            None => Intent::Library(LibraryIntent::SetLiked { what, on: true }),
                        });
                    });
                }
            }))
            .child(art)
            .child(caption);
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.into_any_element()
    }

    fn playlist_row(
        &self,
        slot: usize,
        playlist: &Playlist,
        size: f32,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let index = slot + 1;
        let id = playlist.id;

        let songs = t!("kit.songs", count = playlist.track_count).to_string();
        let length = format_duration_ms(playlist.duration_ms);
        let summary = super::sources::summary(&self.ui, playlist, self.sources.get(&id).map(Vec::as_slice));
        let label = format!(
            "{} — {songs}, {length}, {}, {}",
            playlist.name,
            summary.label,
            summary.sync.label()
        );
        let menu = actions(&self.artwork, &self.ui, playlist, summary.share);
        let more_button = icon_button(
            ElementId::NamedInteger("playlist-more".into(), id.0 as u64),
            IconName::MenuDots,
            t!("playlists.more"),
        )
        .dropdown_menu(menu.clone());
        let more = div()
            .id(("playlist-more-wrap", slot))
            .flex_shrink_0()
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(more_button);

        let meta = div()
            .w_full()
            .truncate()
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child(text!(SharedString::from(if playlist.duration_ms == 0 {
                songs
            } else {
                format!("{songs} · {length}")
            })));

        let caption = v_flex()
            .gap_1()
            .w_full()
            .child(
                h_flex()
                    .h(px(32.))
                    .w_full()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(text!(
                        id = ElementId::NamedInteger("playlist-row-name".into(), id.0 as u64),
                        SharedString::from(playlist.name.clone())
                    )))
                    .child(more),
            )
            .child(meta)
            .child(source_label(&summary, tokens))
            .child(sync_badge(summary.sync, tokens, "playlist-row-sync", id.0 as u64));
        let row = self.tile(
            PlaylistTile {
                index,
                name: &playlist.name,
                label,
                playlist: Some(playlist),
                caption: caption.into_any_element(),
            },
            size,
            tokens,
            window,
            cx,
        );
        div()
            .id(("playlist-context", id.0 as u64))
            .flex_shrink_0()
            .child(row)
            .context_menu(menu)
            .into_any_element()
    }
}
