//! Only the visible rows of cover cards are built.

use au_contracts::engine::{DownloadIntent, Intent, LibraryIntent, PlayTarget, PlaylistIntent, QueueIntent, Start};
use au_contracts::model::Playlist;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{DropdownMenu as _, IconName, icon_button, menu_item};
use au_ui_kit::cover::cover;
use au_ui_kit::track_list::DragTracks;
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div,
    px, text,
};

use crate::tracks::ui::{Load, format_duration_ms};

use super::common::{ask_delete, heart_tile, source_label, sync_badge};
use super::list::PlaylistsView;

impl PlaylistsView {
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
        range
            .map(|row| {
                let mut line = h_flex().items_start().w_full().gap(px(16.)).h(px(size + 116.));
                for index in row * columns..((row + 1) * columns).min(lists.len() + 1) {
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
        let route = Route {
            kind: RouteKind::Playlist,
            id: None,
            text: None,
        };
        let nav = self.ui.nav.clone();
        let nav_key = nav.clone();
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
            .w(px(size))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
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
                    nav_key.go(key_route.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .on_drop(cx.listener(|view, drag: &DragTracks, window, cx| {
                drag.with_target(&view.ui, window, cx, |what, ui, _, _| {
                    ui.engine
                        .dispatch(Intent::Library(LibraryIntent::SetLiked { what, on: true }));
                });
            }))
            .child(heart_tile(px(size), tokens))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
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
        playlist: &Playlist,
        size: f32,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = playlist.id;
        let manual = playlist.rules.is_none();
        let songs = t!("kit.songs", count = playlist.track_count).to_string();
        let length = format_duration_ms(playlist.duration_ms);
        let summary = super::sources::summary(&self.ui, playlist, self.sources.get(&id).map(Vec::as_slice));
        let label = format!(
            "{} — {songs}, {length}, {}, {}",
            playlist.name,
            summary.label,
            summary.sync.label()
        );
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
        let ui = self.ui.clone();
        let quality = self.ui.engine.slices().settings.borrow().downloads_quality();
        let name = playlist.name.clone();
        let share = summary.share;
        let count = playlist.track_count;
        let more_button = icon_button(
            ElementId::NamedInteger("playlist-more".into(), id.0 as u64),
            IconName::MenuDots,
            t!("playlists.more"),
        )
        .dropdown_menu(move |menu, window, _| {
            let menu = au_ui_kit::controls::popup_menu(menu, window);
            let engine_play = engine.clone();
            let engine_next = engine.clone();
            let engine_append = engine.clone();
            let engine_download = engine.clone();
            let ui_delete = ui.clone();
            let name_delete = name.clone();
            let entity_rename = entity.clone();
            let input_rename = input.clone();
            let name_rename = name.clone();
            let menu = menu
                .item(menu_item(t!("kit.menu-play"), IconName::Play, move |_, _| {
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
                .item(menu_item(
                    t!("kit.menu-download"),
                    IconName::CloudDownload,
                    move |_, _| {
                        engine_download.dispatch(Intent::Download(DownloadIntent::Add {
                            what: PlayTarget::Playlist(id),
                            quality,
                        }));
                    },
                ));
            let menu = if share {
                let ui = ui.clone();
                menu.item(menu_item(t!("playlists.share"), IconName::Share, move |window, cx| {
                    super::share::copy(&ui, id, count, window, cx);
                }))
            } else {
                menu
            };
            menu.separator()
                .item(menu_item(t!("playlists.rename"), IconName::Pen, move |window, cx| {
                    input_rename.update(cx, |state, cx| state.set_value(name_rename.clone(), window, cx));
                    let handle = input_rename.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                    entity_rename.update(cx, |view, cx| {
                        view.renaming = Some(id);
                        cx.notify();
                    });
                }))
                .item(menu_item(
                    t!("playlists.delete"),
                    IconName::TrashBinTrash,
                    move |window, cx| ask_delete(&ui_delete, id, &name_delete, window, cx),
                ))
        });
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

        let mut row = div()
            .id(("playlist-row", slot))
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(SharedString::from(label))
            .track_focus(&focus)
            .tab_index(0)
            .w(px(size))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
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
            .on_drop(cx.listener(move |view, drag: &DragTracks, window, cx| {
                if manual {
                    drag.with_target(&view.ui, window, cx, move |what, ui, _, _| {
                        ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Add { id, what }));
                    });
                }
            }))
            .child(cover(playlist.cover, px(size)))
            .child(
                h_flex()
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
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.into_any_element()
    }
}
