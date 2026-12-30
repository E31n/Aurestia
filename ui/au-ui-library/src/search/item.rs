//! One result: its cover with a play button on it, two lines of text, the like and the length.

use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use crate::tracks::ui::{artists_line, format_duration_ms};
use au_ui_kit::controls::{ButtonVariants as _, ContextMenuExt as _, IconSized as _, icon_button, icon_toggle};
use au_ui_kit::track_list::track_menu;
use au_ui_kit::{IconName, Tokens, cover as kit_cover, t};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, FontFeatures, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px,
};

use super::SearchView;
use super::cover::RemoteCover;
use super::highlight::highlighted;
use super::menu::remote_menu;
use super::model::{ItemKind, Row, SearchItem, find_item};
use super::render::{COVER_SIZE, ROW_HEIGHT};

impl SearchView {
    pub(super) fn item_element(
        &self,
        item: &SearchItem,
        rows: Rc<Vec<Row>>,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.selected.as_ref() == Some(&item.key);
        let answered: &str = &item.query;
        let old = answered != self.text.trim();
        let element_id = item.key.element_id();
        let group: SharedString = format!("row-{element_id}").into();
        let title = item_title(item);
        let subtitle = item_subtitle(item);
        let label = if subtitle.is_empty() {
            title.clone()
        } else {
            format!("{title} — {subtitle}")
        };
        let mut text_block = v_flex().flex_1().min_w_0().gap_0p5().child(
            div()
                .truncate()
                .text_size(px(14.0))
                .text_color(tokens.ink)
                .child(highlighted(&title, &item.query, tokens)),
        );
        if !subtitle.is_empty() {
            text_block = text_block.child(
                div()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(highlighted(&subtitle, &item.query, tokens)),
            );
        }
        let base = div()
            .id(element_id)
            .test_support()
            .aria_label(label)
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap_3()
            .px_3();
        if old {
            // Never play or like a result under the next search's name.
            return base
                .opacity(0.6)
                .child(item_cover(item))
                .child(text_block)
                .into_any_element();
        }
        let click = {
            let key = item.key.clone();
            cx.listener(
                move |view: &mut SearchView, event: &ClickEvent, window: &mut Window, cx: &mut Context<SearchView>| {
                    window.focus(&view.focus, cx);
                    view.selected = Some(key.clone());
                    if crate::page::activates_row(event) {
                        view.activate(&key, cx);
                    }
                    cx.notify();
                },
            )
        };
        let mut base = base
            .role(Role::Button)
            .aria_selected(selected)
            .group(group.clone())
            .hover(|style| if selected { style } else { style.bg(tokens.hover) })
            .when(selected, |this| this.bg(tokens.selection))
            .child(self.picture(item, &title, group, cx))
            .child(text_block)
            .on_click(click);
        if let Some(liked) = self.likes.liked(item)
            && let Some(like_id) = item.key.like_id()
        {
            let like_key = item.key.clone();
            let like_label = t!("find.like-song", title = title.clone());
            let like_click = cx.listener(
                move |view: &mut SearchView, _: &ClickEvent, _, cx: &mut Context<SearchView>| {
                    cx.stop_propagation();
                    view.toggle_like(&like_key, cx);
                },
            );
            base = base.child(icon_toggle(like_id, IconName::Heart, like_label, liked).on_click(like_click));
        }
        if let Some(ms) = item_length(item) {
            // The place stays when the length is unknown, so that the hearts are in one line.
            base = base.child(
                div()
                    .flex_shrink_0()
                    .w(px(52.0))
                    .text_right()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .font_features(tabular())
                    .when(ms > 0, |this| this.child(format_duration_ms(u64::from(ms)))),
            );
        }
        let has_menu = matches!(
            &item.kind,
            ItemKind::Track(_) | ItemKind::Lyric(_) | ItemKind::Live { .. }
        );
        if has_menu {
            let key = item.key.clone();
            let base = base.on_mouse_down(
                gpui_kit::MouseButton::Right,
                cx.listener(move |view, _, window, cx| {
                    window.focus(&view.focus, cx);
                    view.selected = Some(key.clone());
                    cx.notify();
                }),
            );
            let menu_rows = rows;
            let menu_key = item.key.clone();
            let menu_ui = self.ui.clone();
            let owner = cx.weak_entity();
            let generation = self.generation;
            let liked = self.likes.liked(item).unwrap_or(false);
            base.context_menu(move |menu, window, cx| {
                let Some(item) = find_item(menu_rows.as_slice(), &menu_key) else {
                    return menu;
                };
                match &item.kind {
                    ItemKind::Track(track) => track_menu(vec![track.id], &menu_ui).apply(menu, window, cx),
                    ItemKind::Lyric(hit) => track_menu(vec![hit.track.id], &menu_ui).apply(menu, window, cx),
                    ItemKind::Live { source, hit } => match &hit.known {
                        Some(known) => track_menu(vec![known.id], &menu_ui).apply(menu, window, cx),
                        None => {
                            let key = menu_key.clone();
                            let owner = owner.clone();
                            let label = if liked {
                                t!("find.remove-like")
                            } else {
                                t!("kit.menu.like")
                            };
                            let like = au_ui_kit::controls::track_menu_item(label, IconName::Heart, move |_, cx| {
                                let _ = owner.update(cx, |view, cx| {
                                    if view.generation == generation {
                                        view.toggle_like(&key, cx);
                                    }
                                });
                            });
                            remote_menu(menu, *source, hit.track.clone(), like, &menu_ui, window, cx)
                        }
                    },
                    _ => menu,
                }
            })
            .into_any_element()
        } else {
            base.into_any_element()
        }
    }

    /// The cover. While the pointer is anywhere on the row, there is a play button on it.
    fn picture(&self, item: &SearchItem, title: &str, group: SharedString, cx: &mut Context<Self>) -> Div {
        let picture = div().relative().flex_shrink_0().child(item_cover(item));
        let Some(play_id) = item.key.play_id() else {
            return picture;
        };
        let key = item.key.clone();
        let play = cx.listener(
            move |view: &mut SearchView, _: &ClickEvent, _, cx: &mut Context<SearchView>| {
                cx.stop_propagation();
                view.play(&key, cx);
            },
        );
        // Enter does the same for the keyboard, so Tab does not stop at a button that nobody sees.
        let button = icon_button(play_id, IconName::Play, t!("find.play-item", title = title.to_owned()))
            .primary()
            .sized(px(28.0), px(14.0))
            .rounded(px(999.0))
            .tab_stop(false)
            .on_click(play);
        picture.child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .invisible()
                .group_hover(group, |style| style.visible())
                .child(button),
        )
    }
}

fn item_title(item: &SearchItem) -> String {
    match &item.kind {
        ItemKind::Track(track) => track.title.clone(),
        ItemKind::Album(album) => album.title.clone(),
        ItemKind::Artist(artist) => artist.name.clone(),
        ItemKind::Playlist(playlist) => playlist.name.clone(),
        ItemKind::Lyric(hit) => hit.track.title.clone(),
        ItemKind::Live { hit, .. } => match &hit.known {
            Some(known) => known.title.clone(),
            None => hit.track.title.clone(),
        },
    }
}

fn item_subtitle(item: &SearchItem) -> String {
    match &item.kind {
        ItemKind::Track(track) => artists_line(&track.artists),
        ItemKind::Album(album) => album
            .artist
            .as_ref()
            .map(|artist| artist.name.clone())
            .unwrap_or_default(),
        ItemKind::Artist(artist) => t!("kit.albums", count = artist.album_count).to_string(),
        ItemKind::Playlist(playlist) => t!("kit.songs", count = playlist.track_count).to_string(),
        ItemKind::Lyric(hit) => hit.line.clone(),
        ItemKind::Live { hit, .. } if hit.video => {
            let channel = hit.track.artists.join(", ");
            if channel.is_empty() {
                t!("find.video").to_string()
            } else {
                format!("{} · {channel}", t!("find.video"))
            }
        }
        ItemKind::Live { hit, .. } => match &hit.known {
            Some(known) => artists_line(&known.artists),
            None => {
                if hit.track.artists.is_empty() {
                    hit.track.album.clone().unwrap_or_default()
                } else {
                    hit.track.artists.join(", ")
                }
            }
        },
    }
}

fn item_cover(item: &SearchItem) -> AnyElement {
    let size = px(COVER_SIZE);
    match &item.kind {
        ItemKind::Track(track) => kit_cover::cover(track.cover, size).into_any_element(),
        ItemKind::Album(album) => kit_cover::cover(album.cover, size).into_any_element(),
        ItemKind::Artist(artist) => kit_cover::cover(artist.cover, size)
            .round(size * 0.5)
            .into_any_element(),
        ItemKind::Playlist(playlist) => kit_cover::cover(playlist.cover, size).into_any_element(),
        ItemKind::Lyric(hit) => kit_cover::cover(hit.track.cover, size).into_any_element(),
        ItemKind::Live { source, hit } => {
            if let Some(key) = &hit.track.cover_key {
                RemoteCover::new(*source, key.clone(), size).into_any_element()
            } else {
                kit_cover::cover(hit.known.as_ref().and_then(|known| known.cover), size).into_any_element()
            }
        }
    }
}

/// `None` for what is no song, 0 for a song whose length nobody knows.
fn item_length(item: &SearchItem) -> Option<u32> {
    match &item.kind {
        ItemKind::Track(track) => Some(track.duration_ms),
        ItemKind::Lyric(hit) => Some(hit.track.duration_ms),
        ItemKind::Live { hit, .. } => Some(match &hit.known {
            Some(known) => known.duration_ms,
            None => hit.track.duration_ms,
        }),
        _ => None,
    }
}

/// Digits of one width.
fn tabular() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    TABULAR.clone()
}
