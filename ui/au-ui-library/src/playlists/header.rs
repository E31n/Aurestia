//! The header of one playlist: cover, facts, actions and the rename field.

use au_contracts::engine::PlayTarget;
use au_contracts::model::Playlist;
use au_ui_kit::controls::{ButtonVariants as _, DropdownMenu as _, IconName, button, field, icon_button, menu_item};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled, TestSupportExt as _, div, px, text,
};

use crate::tracks::ui::format_duration_ms;

use super::common::{ask_delete, playlist_cover, source_label, sync_badge};
use super::detail::PlaylistView;
use super::logic::PlaylistSort;

impl PlaylistView {
    pub(super) fn header(
        &mut self,
        playlist: &Playlist,
        narrow: bool,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = playlist.id;
        let summary = super::sources::summary(&self.ui, playlist, self.sources.as_deref());
        let songs = t!("kit.songs", count = playlist.track_count).to_string();
        let length = format_duration_ms(playlist.duration_ms);
        let meta = format!("{songs} · {length}");

        let covers = self.first_covers();
        let art = playlist_cover(playlist, &covers, crate::detail::art_size(narrow));

        let current_sort = self.sort;
        let sort_entity = cx.entity();
        let label = current_sort
            .map(PlaylistSort::label)
            .unwrap_or_else(|| t!("playlists.sort-order"));
        let sort = button("playlist-sort", label)
            .ghost()
            .icon(IconName::Sort)
            .dropdown_menu(move |menu, window, _| {
                let mut menu = au_ui_kit::controls::popup_menu(menu, window);
                let choices = std::iter::once(None::<PlaylistSort>).chain(PlaylistSort::ALL.into_iter().map(Some));
                for choice in choices {
                    let label = choice
                        .map(PlaylistSort::label)
                        .unwrap_or_else(|| t!("playlists.sort-order"));
                    let icon = if choice.is_some() {
                        IconName::Sort
                    } else {
                        IconName::Playlist2
                    };
                    let entity = sort_entity.clone();
                    let item = menu_item(label, icon, move |_, cx| {
                        entity.update(cx, |view, cx| view.set_sort(choice, cx));
                    })
                    .checked(current_sort == choice);
                    menu = menu.item(item);
                }
                menu
            });

        let entity = cx.entity();
        let input = self.input.clone();
        let ui = self.ui.clone();
        let actions = au_ui_kit::track_list::Menu::collection(&ui, PlayTarget::Playlist(id));
        let name = playlist.name.clone();
        let more = icon_button("playlist-more", IconName::MenuDots, t!("playlists.more")).dropdown_menu(
            move |menu, window, cx| {
                let menu = actions.clone().apply(menu, window, cx);
                let ui_delete = ui.clone();
                let ui_save = ui.clone();
                let name_save = name.clone();
                let name_delete = name.clone();
                let entity_rename = entity.clone();
                let input_rename = input.clone();
                let name_rename = name.clone();
                menu.item(menu_item(
                    t!("playlists.export"),
                    IconName::Export,
                    move |window, cx| {
                        #[cfg(not(target_family = "wasm"))]
                        super::m3u::save(&ui_save, id, &name_save, window, cx);
                        #[cfg(target_family = "wasm")]
                        let _ = (&ui_save, &name_save, window, cx);
                    },
                ))
                .separator()
                .item(menu_item(t!("playlists.rename"), IconName::Pen, move |window, cx| {
                    input_rename.update(cx, |state, cx| state.set_value(name_rename.clone(), window, cx));
                    let handle = input_rename.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                    entity_rename.update(cx, |view, cx| {
                        view.renaming = true;
                        cx.notify();
                    });
                }))
                .item(menu_item(
                    t!("playlists.delete"),
                    IconName::TrashBinTrash,
                    move |window, cx| ask_delete(&ui_delete, id, &name_delete, window, cx),
                ))
            },
        );

        let info = v_flex().min_w_0().flex_1().gap(px(8.));
        let mut actions = crate::detail::playback_actions("playlist", &self.ui, &PlayTarget::Playlist(id));
        if summary.share {
            let ui = self.ui.clone();
            let count = playlist.track_count;
            actions = actions.child(
                button("playlist-share", t!("playlists.share"))
                    .icon(IconName::Share)
                    .on_click(move |_, window, cx| super::share::copy(&ui, id, count, window, cx)),
            );
        }
        if playlist.rules.is_some() {
            let ui = self.ui.clone();
            let playlist = playlist.clone();
            actions = actions.child(
                button("playlist-edit-rules", t!("smart.edit")).on_click(move |_, _, cx| {
                    crate::smart::show(&ui, Some(playlist.clone()), cx);
                }),
            );
        }
        let mut info = info
            .child(
                div()
                    .truncate()
                    .text_size(px(if narrow { 22. } else { 28. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(SharedString::from(playlist.name.clone()))),
            )
            .child(
                h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(SharedString::from(meta))),
                    )
                    .child(source_label(&summary, tokens))
                    .child(sync_badge(summary.sync, tokens, "playlist-sync", id.0 as u64)),
            )
            .child(actions.child(sort).child(more));
        if self.renaming {
            let form = h_flex()
                .id("playlist-rename-form")
                .flex_wrap()
                .test_support()
                .pt_1()
                .items_center()
                .gap_2()
                .child(
                    field(&self.input, t!("playlists.name-label"))
                        .id("playlist-rename-input")
                        .w(px(260.0))
                        .max_w_full(),
                )
                .child(
                    button("playlist-rename-save", t!("playlists.save"))
                        .primary()
                        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.save_rename(cx))),
                )
                .child(
                    button("playlist-rename-cancel", t!("playlists.cancel")).on_click(cx.listener(
                        |view, _: &ClickEvent, _, cx| {
                            view.renaming = false;
                            cx.notify();
                        },
                    )),
                );
            info = info.child(form);
        }
        crate::detail::cover_and_info(art, info.into_any_element(), narrow)
    }
}
