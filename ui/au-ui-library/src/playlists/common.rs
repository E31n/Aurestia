//! Parts shared by the playlist pages: sync badges, covers and the conflict banner.

use super::sources::Sync;
use au_contracts::engine::{Intent, Notice, NoticeLevel, PlaylistIntent};
use au_contracts::model::Playlist;
use au_ui_kit::controls::{ButtonVariants as _, IconName, PopupMenu, button, menu_item};
use au_ui_kit::playlist::Artwork;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Role, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px, text,
};

use crate::tracks::ui::format_duration_ms;

pub(super) fn say(ui: &UiCx, level: NoticeLevel, key: &str, window: &mut Window, cx: &mut App) {
    let notice = Notice {
        level,
        key: key.to_owned(),
        args: Default::default(),
        action: None,
    };
    au_ui_kit::controls::toast(&notice, ui, window, cx);
}

/// The library can additionally export files and share compatible server playlists.
pub(super) fn actions(
    artwork: &Artwork,
    ui: &UiCx,
    playlist: &Playlist,
    share: bool,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + use<> {
    let actions = artwork.menu(ui, playlist);
    let ui = ui.clone();
    let id = playlist.id;
    let count = playlist.track_count;
    #[cfg(not(target_family = "wasm"))]
    let name = playlist.name.clone();
    move |menu, window, cx| {
        actions.apply(menu, window, cx, |menu| {
            let menu = if share {
                let ui = ui.clone();
                menu.item(menu_item(t!("playlists.share"), IconName::Share, move |window, cx| {
                    super::share::copy(&ui, id, count, window, cx);
                }))
            } else {
                menu
            };
            #[cfg(not(target_family = "wasm"))]
            let menu = {
                let ui = ui.clone();
                let name = name.clone();
                menu.item(menu_item(
                    t!("playlists.export"),
                    IconName::Export,
                    move |window, cx| {
                        super::m3u::save(&ui, id, &name, window, cx);
                    },
                ))
            };
            menu
        })
    }
}

pub(super) fn sync_badge(sync: Sync, tokens: &Tokens, prefix: &'static str, key: u64) -> AnyElement {
    let (icon, colour) = match sync {
        Sync::Unsynced => (IconName::Monitor, tokens.ink_muted),
        Sync::Synced | Sync::ServerOnly => (IconName::CheckCircle, tokens.positive),
        Sync::Pending => (IconName::CloudSync, tokens.warning),
        Sync::Conflict => (IconName::DangerTriangle, tokens.danger),
        Sync::Unknown => (IconName::InfoCircle, tokens.ink_muted),
    };
    let label = sync.label();
    let text_id = ElementId::NamedInteger(format!("{prefix}-text").into(), key);
    h_flex()
        .id((prefix, key))
        .test_support()
        .role(Role::Status)
        .aria_label(label.clone())
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .child(Icon::new(icon).with_size(px(14.0)).text_color(colour))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(colour)
                .child(text!(id = text_id, label)),
        )
        .into_any_element()
}

pub(super) fn source_label(summary: &super::sources::Summary, tokens: &Tokens) -> AnyElement {
    h_flex()
        .items_center()
        .min_w_0()
        .gap_1()
        .text_color(tokens.ink_muted)
        .child(Icon::new(summary.icon).with_size(px(14.)))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .child(text!(summary.label.clone())),
        )
        .into_any_element()
}

pub(super) fn heart_tile(size: Pixels, tokens: &Tokens) -> AnyElement {
    let icon_size = px((size.as_f32() * 0.35).max(20.0));
    let radius = if size.as_f32() > 100.0 { 12.0 } else { 8.0 };
    div()
        .size(size)
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(tokens.surface_raised)
        .flex()
        .items_center()
        .justify_center()
        .child(
            Icon::new(IconName::Heart)
                .with_size(icon_size)
                .text_color(tokens.accent),
        )
        .into_any_element()
}

pub(super) fn conflict_banner(ui: &UiCx, playlist: &Playlist, tokens: &Tokens) -> AnyElement {
    let id = playlist.id;
    let songs = t!("kit.songs", count = playlist.track_count).to_string();
    let yours = t!(
        "playlists.conflict-yours",
        name = playlist.name.clone(),
        songs = songs,
        length = format_duration_ms(playlist.duration_ms)
    );
    let keep_engine = ui.engine.clone();
    let keep = button("playlist-keep-mine", t!("playlists.conflict-keep-mine"))
        .primary()
        .on_click(move |_, _, _| {
            keep_engine.dispatch(Intent::Playlist(PlaylistIntent::KeepMine { id }));
        });
    let take_engine = ui.engine.clone();
    let take = button("playlist-take-theirs", t!("playlists.conflict-take-theirs")).on_click(move |_, _, _| {
        take_engine.dispatch(Intent::Playlist(PlaylistIntent::TakeTheirs { id }));
    });
    h_flex()
        .id("playlist-conflict")
        .test_support()
        .w_full()
        .flex_shrink_0()
        .items_start()
        .gap_3()
        .p_3()
        .rounded(px(8.0))
        .bg(tokens.surface)
        .border_1()
        .border_color(tokens.warning)
        .child(
            Icon::new(IconName::DangerTriangle)
                .with_size(px(18.0))
                .text_color(tokens.warning),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(t!("playlists.conflict-title"))),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(yours)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("playlists.conflict-theirs"))),
                )
                .child(h_flex().pt_1().gap_2().child(keep).child(take)),
        )
        .into_any_element()
}
