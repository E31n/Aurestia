//! Download progress, recovery actions and removal by version.

use std::ops::Range;

use au_contracts::engine::{
    DownloadIntent, DownloadItem, DownloadState, DownloadsSlice, Intent, PlayTarget, Quality, SettingKey,
    SettingsIntent,
};
use au_contracts::error::ErrorCode;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::Network;
use au_ui_kit::controls::{ContextMenuExt as _, IconName, button, popup_menu, track_menu_item};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, div, px, relative, text,
};

use super::DownloadsView;
use super::ROW_HEIGHT;
use super::error::error_sentence;
use super::format::{format_bytes, fraction};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Stop,
    Delete,
    Retry,
    OpenSettings,
    AllowMetered,
}

impl DownloadsView {
    pub(super) fn render_rows(
        &mut self,
        slice: &DownloadsSlice,
        range: Range<usize>,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        self.load_covers(slice, range.clone(), cx);
        let settings = self.ui.engine.slices().settings.borrow().clone();
        let blocked_by = match self.ui.engine.slices().system.borrow().network {
            Network::Metered if !settings.downloads_metered() => Some(Network::Metered),
            Network::Offline => Some(Network::Offline),
            _ => None,
        };
        let quality = settings.downloads_quality();
        let mut rows = Vec::with_capacity(range.len());
        for index in range {
            let Some(item) = slice.items.get(index) else {
                continue;
            };
            rows.push(self.render_row(item, blocked_by, quality, narrow, &tokens));
        }
        rows
    }

    fn render_row(
        &self,
        item: &DownloadItem,
        blocked_by: Option<Network>,
        quality: Quality,
        narrow: bool,
        tokens: &Tokens,
    ) -> AnyElement {
        let state_word = state_word(item.state);
        let state_colour = state_colour(item, tokens);
        let reason = reason(item, blocked_by);
        let total = item.bytes_total.filter(|&total| total > 0 && total >= item.bytes_done);
        let detail = detail_text(item, total);
        let cover_id = self.covers.get(&item.track).copied().flatten();
        let primary = action_for(item, blocked_by == Some(Network::Metered));
        let action = self.action_button(item, primary, quality);
        let title = SharedString::from(item.title.clone());
        let mut content = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .truncate()
                    .text_size(px(14.0))
                    .text_color(tokens.ink)
                    .child(text!(title)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.0))
                            .text_color(state_colour)
                            .child(text!(state_word)),
                    )
                    .when_some(reason, |this, sentence| {
                        this.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(tokens.ink_muted)
                                .child(text!(sentence)),
                        )
                    }),
            );
        if !matches!(item.state, DownloadState::Done)
            && let Some(bar) = fraction(item.bytes_done, total)
        {
            content = content.child(
                div()
                    .w_full()
                    .h(px(4.0))
                    .rounded_full()
                    .bg(tokens.surface_raised)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(bar))
                            .rounded_full()
                            .bg(bar_colour(item, tokens)),
                    ),
            );
        }
        let mut right = (if narrow {
            v_flex().items_end().gap_1()
        } else {
            h_flex().items_center().gap_3()
        })
        .flex_shrink_0();
        if let Some(detail) = detail {
            right = right.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(detail)),
            );
        }
        right = right.child(if narrow { action.h(px(44.)) } else { action });
        let row = div()
            .id(("download-row", item.version.0 as u64))
            .test_support()
            .role(Role::ListItem)
            .w_full()
            .h(px(if narrow { 96. } else { ROW_HEIGHT }))
            .flex()
            .items_center()
            .gap_3()
            .px_1()
            .when(!narrow, |this| this.child(cover(cover_id, px(40.0))))
            .child(content)
            .child(right);
        if matches!(primary, Action::Stop | Action::Delete) {
            return row.into_any_element();
        }
        let engine = self.ui.engine.clone();
        let version = item.version;
        let label = t!("downloads.delete-track", title = item.title.as_str());
        row.context_menu(move |menu, window, _| {
            let engine = engine.clone();
            popup_menu(menu, window).item(track_menu_item(
                label.clone(),
                IconName::TrashBinMinimalistic,
                move |_, _| engine.dispatch(Intent::Download(DownloadIntent::Cancel { version })),
            ))
        })
        .into_any_element()
    }

    fn action_button(&self, item: &DownloadItem, action: Action, quality: Quality) -> Button {
        let id = ("download-action", item.version.0 as u64);
        let engine = self.ui.engine.clone();
        let nav = self.ui.nav.clone();
        let version = item.version;
        let track = item.track;
        let title = item.title.as_str();
        match action {
            Action::Stop => button(id, t!("downloads.stop"))
                .accessibility_label(t!("downloads.stop-track", title = title))
                .on_click(move |_, _, _| {
                    engine.dispatch(Intent::Download(DownloadIntent::Cancel { version }));
                }),
            Action::Delete => button(id, t!("downloads.delete"))
                .accessibility_label(t!("downloads.delete-track", title = title))
                .on_click(move |_, _, _| {
                    engine.dispatch(Intent::Download(DownloadIntent::Cancel { version }));
                }),
            Action::Retry => button(id, t!("downloads.retry"))
                .accessibility_label(t!("downloads.retry-track", title = title))
                .on_click(move |_, _, _| {
                    engine.dispatch(Intent::Download(DownloadIntent::Add {
                        what: PlayTarget::Tracks(vec![track]),
                        quality,
                    }));
                }),
            Action::OpenSettings => button(id, t!("downloads.open-settings")).on_click(move |_, _, cx| {
                nav.go(
                    Route {
                        kind: RouteKind::Settings,
                        id: None,
                        text: Some("downloads".to_owned()),
                    },
                    cx,
                );
            }),
            Action::AllowMetered => button(id, t!("downloads.allow-metered")).on_click(move |_, _, _| {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: SettingKey::DownloadsMetered,
                    value: serde_json::Value::Bool(true),
                }));
            }),
        }
    }
}

fn state_word(state: DownloadState) -> SharedString {
    match state {
        DownloadState::Queued => t!("downloads.state-queued"),
        DownloadState::Running => t!("downloads.state-running"),
        DownloadState::Done => t!("downloads.state-done"),
        DownloadState::Failed => t!("downloads.state-failed"),
        DownloadState::Paused => t!("downloads.state-paused"),
        _ => t!("downloads.state-unknown"),
    }
}

fn is_storage_full(item: &DownloadItem) -> bool {
    item.error
        .as_ref()
        .is_some_and(|error| matches!(&error.code, ErrorCode::StorageFull))
}

fn state_colour(item: &DownloadItem, tokens: &Tokens) -> Hsla {
    match item.state {
        DownloadState::Running => tokens.accent,
        DownloadState::Done => tokens.positive,
        DownloadState::Failed => tokens.danger,
        DownloadState::Paused if is_storage_full(item) => tokens.warning,
        _ => tokens.ink_muted,
    }
}

fn bar_colour(item: &DownloadItem, tokens: &Tokens) -> Hsla {
    match item.state {
        DownloadState::Running => tokens.accent,
        DownloadState::Failed => tokens.danger,
        DownloadState::Paused if is_storage_full(item) => tokens.warning,
        _ => tokens.ink_subtle,
    }
}

fn reason(item: &DownloadItem, blocked_by: Option<Network>) -> Option<SharedString> {
    match item.state {
        DownloadState::Failed => Some(error_sentence(item.error.as_ref())),
        DownloadState::Paused => {
            if is_storage_full(item) {
                Some(t!("downloads.error-storage-full"))
            } else if item.error.is_some() {
                Some(error_sentence(item.error.as_ref()))
            } else {
                Some(t!("downloads.reason-paused"))
            }
        }
        DownloadState::Queued => match blocked_by {
            Some(Network::Metered) => Some(t!("downloads.reason-metered")),
            Some(Network::Offline) => Some(t!("downloads.reason-offline")),
            _ => None,
        },
        _ => None,
    }
}

fn detail_text(item: &DownloadItem, total: Option<u64>) -> Option<SharedString> {
    if matches!(item.state, DownloadState::Done) {
        return Some(SharedString::from(format_bytes(item.bytes_done)));
    }
    match total {
        Some(total) => {
            let done = format_bytes(item.bytes_done);
            let total = format_bytes(total);
            Some(t!("downloads.bytes-of", done = done.as_str(), total = total.as_str()))
        }
        None if item.bytes_done > 0 => Some(SharedString::from(format_bytes(item.bytes_done))),
        None => None,
    }
}

fn action_for(item: &DownloadItem, metered_blocked: bool) -> Action {
    if matches!(item.state, DownloadState::Done) {
        return Action::Delete;
    }
    if matches!(item.state, DownloadState::Failed) {
        return Action::Retry;
    }
    if matches!(item.state, DownloadState::Queued) {
        return if metered_blocked {
            Action::AllowMetered
        } else {
            Action::Stop
        };
    }
    if matches!(item.state, DownloadState::Paused) {
        return if is_storage_full(item) {
            Action::OpenSettings
        } else if item.error.is_some() {
            Action::Retry
        } else {
            Action::Delete
        };
    }
    Action::Stop
}
