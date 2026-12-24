//! Rows of subfolders and songs inside a folder.

use std::ops::Range;

use au_contracts::engine::{Intent, PlayTarget, QueueIntent, Start};
use au_contracts::model::ArtistRef;
use au_ui_kit::controls::{ButtonVariants as _, ContextMenuExt as _, IconName, Sizable as _, menu_item};
use au_ui_kit::track_list::track_menu;
use au_ui_kit::{Tokens, cover, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px,
};

use super::FolderView;
use super::ROW_HEIGHT;

impl FolderView {
    pub(super) fn render_folder_rows(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        let mut rows = Vec::with_capacity(range.len());
        for index in range {
            let Some(entry) = self.folders.get(index) else {
                continue;
            };
            let path = entry.path.clone();
            let source = self.source;
            let label = Self::folder_row_label(&entry.name, entry.tracks);
            let click = cx.listener(move |view: &mut FolderView, _: &ClickEvent, _, cx| {
                view.navigate(path.clone(), cx);
            });
            let menu_path = entry.path.clone();
            let menu_ui = self.ui.clone();
            let row = Button::new(("folder-row", index))
                .ghost()
                .w_full()
                .h(px(ROW_HEIGHT))
                .accessibility_label(label)
                .on_click(click)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .child(
                            Icon::new(IconName::Folder)
                                .with_size(gpui_kit::component::Size::Size(px(18.0)))
                                .text_color(tokens.ink_muted),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(tokens.ink)
                                .child(entry.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(tokens.ink_subtle)
                                .child(t!("find.folder-songs", count = entry.tracks)),
                        ),
                )
                .context_menu(move |menu, _, _| {
                    let Some(source) = source else {
                        return menu;
                    };
                    let path = menu_path.clone();
                    let engine = menu_ui.engine.clone();
                    menu.item(menu_item(t!("find.folder-play"), IconName::Play, move |_, _| {
                        engine.dispatch(Intent::Queue(QueueIntent::Play {
                            what: PlayTarget::Folder { source, path: path.clone() },
                            start: Start::First,
                            shuffle: None,
                        }));
                    }))
                });
            rows.push(row.into_any_element());
        }
        rows
    }

    pub(super) fn render_track_rows(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        let focus = self.tracks_focus.clone();
        let mut rows = Vec::with_capacity(range.len());
        for index in range {
            let Some(track) = self.tracks.get(index) else {
                continue;
            };
            let id = track.id;
            let selected = self.selected_track == Some(id);
            let label = Self::track_row_label(&track.title, &track.artists);
            let title = track.title.clone();
            let artists = artists_line(&track.artists);
            let duration = fmt_duration(track.duration_ms);
            let cover_id = track.cover;
            let liked = track.state.liked;
            let click = {
                let focus = focus.clone();
                cx.listener(
                    move |view: &mut FolderView,
                          event: &ClickEvent,
                          window: &mut Window,
                          cx: &mut Context<FolderView>| {
                        window.focus(&focus, cx);
                        view.click_track(id, event.click_count() >= 2, cx);
                    },
                )
            };
            let menu_id = track.id;
            let menu_ui = self.ui.clone();
            let row = div()
                .id(("folder-track", id.0 as u64))
                .test_support()
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(selected)
                .h(px(ROW_HEIGHT))
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .when(selected, |this| this.bg(tokens.selection))
                .child(cover::cover(cover_id, px(32.0)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(div().truncate().text_size(px(14.0)).text_color(tokens.ink).child(title))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(tokens.ink_muted)
                                .child(artists),
                        ),
                )
                .child(div().text_size(px(12.0)).text_color(tokens.ink_muted).child(duration))
                .child(
                    Icon::new(IconName::Heart)
                        .with_size(gpui_kit::component::Size::Size(px(16.0)))
                        .text_color(if liked { tokens.accent } else { tokens.ink_subtle }),
                )
                .on_click(click)
                .context_menu(move |menu, window, cx| {
                    track_menu(vec![menu_id], &menu_ui).apply(menu, window, cx)
                });
            rows.push(row.into_any_element());
        }
        rows
    }
}

pub(super) fn artists_line(artists: &[ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn fmt_duration(ms: u32) -> String {
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}
