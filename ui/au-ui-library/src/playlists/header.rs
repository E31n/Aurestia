//! The header of one playlist: cover, facts, actions and playlist menu.

use au_contracts::engine::PlayTarget;
use au_contracts::model::Playlist;
use au_ui_kit::controls::{
    ButtonVariants as _, ContextMenuExt as _, DropdownMenu as _, IconName, button, icon_button, menu_item,
};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled,
    div, px, text,
};

use crate::tracks::ui::format_duration_ms;

use super::common::{actions, source_label, sync_badge};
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

        let menu = actions(&self.artwork, &self.ui, playlist, summary.share);
        let size = crate::detail::art_size(narrow);
        let art = div()
            .id("playlist-header-art")
            .size(size)
            .flex_shrink_0()
            .child(self.artwork.picture(playlist, size))
            .context_menu(menu.clone())
            .into_any_element();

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

        let more = icon_button("playlist-more", IconName::MenuDots, t!("playlists.more")).dropdown_menu(menu);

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
        let info = info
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
        crate::detail::cover_and_info(art, info.into_any_element(), narrow)
    }
}
