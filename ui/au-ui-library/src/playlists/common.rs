//! Parts shared by the playlist pages: sync badges, covers and the conflict banner.

use super::sources::Sync;
use au_contracts::engine::{Intent, Notice, NoticeLevel, PlaylistIntent};
use au_contracts::ids::{CoverId, PlaylistId};
use au_contracts::model::Playlist;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Role,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px, text,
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

/// Deleting cannot be undone, so it asks first.
pub(super) fn ask_delete(ui: &UiCx, id: PlaylistId, name: &str, window: &mut Window, cx: &mut App) {
    let ui = ui.clone();
    let name = name.to_owned();
    window.open_alert_dialog(cx, move |alert, _, _| {
        let ui = ui.clone();
        alert
            .title(t!("playlists.delete-title", name = name.clone()))
            .description(t!("playlists.delete-help"))
            .confirm()
            .ok_text(t!("playlists.delete"))
            .cancel_text(t!("playlists.cancel"))
            .on_ok(move |_, _, cx| {
                ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Delete { id }));
                ui.nav.go(
                    Route {
                        kind: RouteKind::Playlists,
                        id: None,
                        text: None,
                    },
                    cx,
                );
                true
            })
    });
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

/// The cover of a playlist, or a small collage of its first songs when it has none.
pub(super) fn playlist_cover(playlist: &Playlist, covers: &[Option<CoverId>], size: Pixels) -> AnyElement {
    if let Some(id) = playlist.cover {
        return cover(Some(id), size).into_any_element();
    }
    let found: Vec<CoverId> = covers.iter().flatten().copied().take(4).collect();
    match found.len() {
        0 => cover(None, size).into_any_element(),
        1 => cover(Some(found[0]), size).into_any_element(),
        _ => {
            let tile = px(((size.as_f32() - 2.0) / 2.0).max(1.0));
            let slots = [
                Some(found[0]),
                found.get(1).copied(),
                found.get(2).copied(),
                found.get(3).copied(),
            ];
            v_flex()
                .gap(px(2.0))
                .child(collage_row(slots[0], slots[1], tile))
                .child(collage_row(slots[2], slots[3], tile))
                .into_any_element()
        }
    }
}

fn collage_row(first: Option<CoverId>, second: Option<CoverId>, tile: Pixels) -> impl IntoElement {
    h_flex()
        .gap(px(2.0))
        .child(cover(first, tile))
        .child(cover(second, tile))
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

pub(super) fn cover_and_info(art: AnyElement, info: AnyElement, narrow: bool) -> AnyElement {
    if narrow {
        v_flex()
            .w_full()
            .flex_shrink_0()
            .items_start()
            .gap_4()
            .child(art)
            .child(info)
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .flex_shrink_0()
            .items_start()
            .gap_6()
            .child(art)
            .child(info)
            .into_any_element()
    }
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
