//! The rows of the playlists page: liked songs and each playlist.

use au_contracts::engine::{
    DownloadIntent, Intent, LibraryIntent, PlayTarget, PlaylistIntent, QueueIntent, Start,
};
use au_contracts::model::Playlist;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{DropdownMenu as _, IconName, icon_button, menu_item};
use au_ui_kit::cover::cover;
use au_ui_kit::track_list::DragTracks;
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px, text,
};

use crate::tracks::ui::{Load, format_duration_ms};

use super::common::{heart_tile, sync_badge, sync_label};
use super::list::{Editor, PlaylistsView};

impl PlaylistsView {
    pub(super) fn render_rows(&mut self, range: std::ops::Range<usize>, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        let mut out = Vec::with_capacity(range.len());
        for index in range {
            if index == 0 {
                out.push(self.liked_row(&tokens, window, cx));
                continue;
            }
            let playlist = match &self.playlists {
                Load::Ready(list) => list.get(index - 1).cloned(),
                _ => None,
            };
            match playlist {
                Some(playlist) => out.push(self.playlist_row(index - 1, playlist, &tokens, window, cx)),
                None => out.push(
                    div()
                        .id(("playlist-empty", index))
                        .h(px(64.0))
                        .w_full()
                        .flex()
                        .items_center()
                        .px(px(8.0))
                        .child(
                            v_flex()
                                .gap_1()
                                .child(div().text_size(px(14.0)).child(text!(t!("playlists.no-playlists-title"))))
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(tokens.ink_muted)
                                        .child(text!(t!("playlists.no-playlists-help"))),
                                ),
                        )
                        .into_any_element(),
                ),
            }
        }
        out
    }

    fn liked_row(&self, tokens: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.liked_total.unwrap_or(0);
        let name = t!("playlists.liked-songs");
        let songs = t!("kit.songs", count = count);
        let label = format!("{name} — {songs}");
        let route = Route {
            kind: RouteKind::Playlist,
            id: None,
            text: None,
        };
        let nav = self.ui.nav.clone();
        let focus = self.focus.get(0).clone();
        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let click_route = route.clone();
        let key_route = route;
        let mut row = div()
            .id("liked-songs-row")
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&focus)
            .tab_index(0)
            .h(px(64.0))
            .w_full()
            .flex()
            .items_center()
            .gap_4()
            .px(px(8.0))
            .rounded(px(8.0))
            .hover(|style| style.bg(tokens.surface))
            .on_click(move |_: &ClickEvent, window, cx| {
                window.focus(&click_focus, cx);
                nav.go(click_route.clone(), cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    nav.go(key_route.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .on_drop(cx.listener(|view, drag: &DragTracks, _, cx| {
                if drag.0.is_empty() {
                    return;
                }
                view.ui.engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
                    what: PlayTarget::Tracks(drag.0.clone()),
                    on: true,
                }));
                cx.notify();
            }))
            .child(heart_tile(px(48.0), tokens))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15.0))
                            .child(text!(id = "liked-songs-name", name)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = "liked-songs-meta", songs)),
                    ),
            );
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.into_any_element()
    }

    fn playlist_row(
        &self,
        slot: usize,
        playlist: Playlist,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = playlist.id;
        let songs = t!("kit.songs", count = playlist.track_count).to_string();
        let length = format_duration_ms(playlist.duration_ms);
        let sync = sync_label(playlist.sync).to_string();
        let label = format!("{} — {songs}, {length}, {sync}", playlist.name);
        let route = Route {
            kind: RouteKind::Playlist,
            id: Some(id.0),
            text: None,
        };
        let nav = self.ui.nav.clone();
        let nav_key = self.ui.nav.clone();
        let route_key = route.clone();
        let focus = self.focus.get(slot + 1).clone();
        let click_focus = focus.clone();
        let check_focus = focus.clone();

        let entity = cx.entity();
        let input = self.input.clone();
        let engine = self.ui.engine.clone();
        let nav_more = self.ui.nav.clone();
        let quality = self.ui.engine.slices().settings.borrow().downloads_quality();
        let name = playlist.name.clone();
        let more_button = icon_button(
            ElementId::NamedInteger("playlist-more".into(), id.0 as u64),
            IconName::MenuDots,
            t!("playlists.more"),
        )
        .dropdown_menu(move |menu, _, _| {
            let engine_play = engine.clone();
            let engine_next = engine.clone();
            let engine_append = engine.clone();
            let engine_download = engine.clone();
            let engine_delete = engine.clone();
            let nav_delete = nav_more.clone();
            let entity_rename = entity.clone();
            let input_rename = input.clone();
            let name_rename = name.clone();
            menu.item(menu_item(t!("kit.menu-play"), IconName::Play, move |_, _| {
                engine_play.dispatch(Intent::Queue(QueueIntent::Play {
                    what: PlayTarget::Playlist(id),
                    start: Start::First,
                    shuffle: None,
                }));
            }))
            .item(menu_item(
                t!("kit.menu-play-next"),
                IconName::ListArrowUp,
                move |_, _| {
                    engine_next.dispatch(Intent::Queue(QueueIntent::PlayNext {
                        what: PlayTarget::Playlist(id),
                    }));
                },
            ))
            .item(menu_item(
                t!("kit.menu-add-to-queue"),
                IconName::ListArrowDown,
                move |_, _| {
                    engine_append.dispatch(Intent::Queue(QueueIntent::Append {
                        what: PlayTarget::Playlist(id),
                    }));
                },
            ))
            .separator()
            .item(menu_item(t!("kit.menu-download"), IconName::CloudDownload, move |_, _| {
                engine_download.dispatch(Intent::Download(DownloadIntent::Add {
                    what: PlayTarget::Playlist(id),
                    quality,
                }));
            }))
            .separator()
            .item(menu_item(t!("playlists.rename"), IconName::Pen, move |window, cx| {
                input_rename.update(cx, |state, cx| state.set_value(name_rename.clone(), window, cx));
                let handle = input_rename.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                let _ = entity_rename.update(cx, |view, cx| {
                    view.editor = Some(Editor::Rename(id));
                    cx.notify();
                });
            }))
            .item(menu_item(
                t!("playlists.delete"),
                IconName::TrashBinTrash,
                move |_, cx| {
                    engine_delete.dispatch(Intent::Playlist(PlaylistIntent::Delete { id }));
                    nav_delete.go(
                        Route {
                            kind: RouteKind::Playlists,
                            id: None,
                            text: None,
                        },
                        cx,
                    );
                },
            ))
        });
        let more = div()
            .id(("playlist-more-wrap", slot))
            .flex_shrink_0()
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(more_button);

        let mut meta = h_flex().items_center().gap_2();
        meta = meta.child(
            div()
                .text_size(px(12.0))
                .text_color(tokens.ink_muted)
                .child(text!(SharedString::from(format!("{songs} · {length}")))),
        );
        meta = meta.child(sync_badge(playlist.sync, tokens, "playlist-row-sync", id.0 as u64));

        let mut row = div()
            .id(("playlist-row", slot))
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(SharedString::from(label))
            .track_focus(&focus)
            .tab_index(0)
            .h(px(64.0))
            .w_full()
            .flex()
            .items_center()
            .gap_4()
            .px(px(8.0))
            .rounded(px(8.0))
            .hover(|style| style.bg(tokens.surface))
            .on_click(move |_: &ClickEvent, window, cx| {
                window.focus(&click_focus, cx);
                nav.go(route.clone(), cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    nav_key.go(route_key.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .on_drop(cx.listener(move |view, drag: &DragTracks, _, cx| {
                if drag.0.is_empty() {
                    return;
                }
                view.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Add {
                    id,
                    what: PlayTarget::Tracks(drag.0.clone()),
                }));
                cx.notify();
            }))
            .child(cover(playlist.cover, px(48.0)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15.0))
                            .child(text!(id = ElementId::NamedInteger("playlist-row-name".into(), id.0 as u64), SharedString::from(playlist.name.clone()))),
                    )
                    .child(meta),
            )
            .child(more);
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.into_any_element()
    }
}
