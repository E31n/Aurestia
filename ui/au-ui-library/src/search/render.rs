//! The search field and the sections of results, drawn as one virtual list.

use std::ops::Range;
use std::rc::Rc;

use au_contracts::model::ArtistRef;
use au_ui_kit::controls::{ContextMenuExt as _, empty_state, field, icon_toggle, skeleton};
use au_ui_kit::track_list::track_menu;
use au_ui_kit::{IconName, Tokens, cover as kit_cover, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Render, Role, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px, text, uniform_list,
};

use super::SearchView;
use super::cover::RemoteCover;
use super::highlight::highlighted;
use super::menu::remote_menu;
use super::model::{ItemKind, Row, SearchItem, find_item};

const ROW_HEIGHT: f32 = 44.0;

impl SearchView {
    fn results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.rows.len();
        let list = uniform_list(
            "search-results",
            count,
            cx.processor(
                move |view: &mut SearchView,
                      range: Range<usize>,
                      _window: &mut Window,
                      cx: &mut Context<SearchView>| view.render_rows(range, cx),
            ),
        )
        .size_full()
        .track_scroll(&self.scroll);
        let mut outer = div()
            .id("search-result-list")
            .test_support()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let handled = match event.keystroke.key.as_str() {
                    "down" => view.move_selection(1, cx),
                    "up" => view.move_selection(-1, cx),
                    "enter" if !event.is_held => view.activate_selected(cx),
                    _ => false,
                };
                if handled {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(list);
        if self.focus.is_focused(window) && window.last_input_was_keyboard() {
            outer = outer.focus_ring_style(window, cx);
        }
        outer.into_any_element()
    }

    pub(super) fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        let rows = self.rows.clone();
        let mut out = Vec::with_capacity(range.len());
        for index in range {
            let Some(row) = rows.get(index) else {
                continue;
            };
            let element = match row {
                Row::Header(title) => div()
                    .h(px(ROW_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(title.clone()))
                    .into_any_element(),
                Row::Note { text: message, error } => div()
                    .h(px(ROW_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .text_color(if *error { tokens.danger } else { tokens.ink_muted })
                    .child(text!(message.clone()))
                    .into_any_element(),
                Row::Item(item) => {
                    let selected = self.selected.as_ref() == Some(&item.key);
                    self.item_element(item, selected, rows.clone(), &tokens, cx)
                }
            };
            out.push(element);
        }
        out
    }

    fn item_element(
        &self,
        item: &SearchItem,
        selected: bool,
        rows: Rc<Vec<Row>>,
        tokens: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let element_id = item.key.element_id();
        let title = item_title(item);
        let subtitle = item_subtitle(item);
        let label = if subtitle.is_empty() {
            title.clone()
        } else {
            format!("{title} — {subtitle}")
        };
        let cover = item_cover(item);
        let mut text_block = v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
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
        let click = {
            let key = item.key.clone();
            cx.listener(
                move |view: &mut SearchView,
                      event: &ClickEvent,
                      window: &mut Window,
                      cx: &mut Context<SearchView>| {
                    window.focus(&view.focus, cx);
                    view.selected = Some(key.clone());
                    if event.click_count() >= 2 {
                        view.activate(&key, cx);
                    }
                    cx.notify();
                },
            )
        };
        let mut base = div()
            .id(element_id)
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
            .child(cover)
            .child(text_block)
            .on_click(click);
        if let Some(liked) = item_liked(item)
            && let Some(like_id) = item.key.like_id()
        {
            let like_key = item.key.clone();
            let like_label = t!("find.like-song", title = title.clone());
            let like_click = cx.listener(
                move |view: &mut SearchView,
                      _: &ClickEvent,
                      _,
                      cx: &mut Context<SearchView>| {
                    cx.stop_propagation();
                    view.toggle_like(&like_key, cx);
                },
            );
            base = base.child(icon_toggle(like_id, IconName::Heart, like_label, liked).on_click(like_click));
        }
        let has_menu = matches!(
            &item.kind,
            ItemKind::Track(_) | ItemKind::Lyric(_) | ItemKind::Live { .. }
        );
        if has_menu {
            let menu_rows = rows;
            let menu_key = item.key.clone();
            let menu_ui = self.ui.clone();
            base.context_menu(move |menu, window, cx| {
                let Some(item) = find_item(menu_rows.as_slice(), &menu_key) else {
                    return menu;
                };
                match &item.kind {
                    ItemKind::Track(track) => track_menu(vec![track.id], &menu_ui).apply(menu, window, cx),
                    ItemKind::Lyric(hit) => track_menu(vec![hit.track.id], &menu_ui).apply(menu, window, cx),
                    ItemKind::Live { source, hit } => match &hit.known {
                        Some(known) => track_menu(vec![known.id], &menu_ui).apply(menu, window, cx),
                        None => remote_menu(menu, *source, hit.track.clone(), &menu_ui, window, cx),
                    },
                    _ => menu,
                }
            })
            .into_any_element()
        } else {
            base.into_any_element()
        }
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let search_field = field(&self.input, t!("find.search-label"))
            .id("search-input")
            .w_full();
        let header = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(tokens.border)
            .bg(tokens.surface)
            .child(div().flex_1().min_w_0().child(search_field));
        let body = if self.text.trim().is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state(
                    IconName::Search,
                    t!("find.search-empty-title"),
                    t!("find.search-empty-help"),
                ))
                .into_any_element()
        } else if self.rows.is_empty() {
            div()
                .size_full()
                .p_4()
                .child(v_flex().gap_3().children((0..6).map(|_| skeleton(px(240.0), px(14.0)))))
                .into_any_element()
        } else {
            self.results(window, cx)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .text_size(px(14.0))
            .child(header)
            .child(div().flex_1().min_h_0().relative().child(body))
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
    match &item.kind {
        ItemKind::Track(track) => kit_cover::cover(track.cover, px(32.0)).into_any_element(),
        ItemKind::Album(album) => kit_cover::cover(album.cover, px(32.0)).into_any_element(),
        ItemKind::Artist(artist) => kit_cover::cover(artist.cover, px(32.0)).into_any_element(),
        ItemKind::Playlist(playlist) => kit_cover::cover(playlist.cover, px(32.0)).into_any_element(),
        ItemKind::Lyric(hit) => kit_cover::cover(hit.track.cover, px(32.0)).into_any_element(),
        ItemKind::Live { source, hit } => {
            if let Some(key) = &hit.track.cover_key {
                RemoteCover::new(*source, key.clone(), px(32.0)).into_any_element()
            } else if let Some(cover) = hit.known.as_ref().and_then(|known| known.cover) {
                kit_cover::cover(Some(cover), px(32.0)).into_any_element()
            } else {
                kit_cover::cover(None, px(32.0)).into_any_element()
            }
        }
    }
}

fn item_liked(item: &SearchItem) -> Option<bool> {
    match &item.kind {
        ItemKind::Track(track) => Some(track.state.liked),
        ItemKind::Lyric(hit) => Some(hit.track.state.liked),
        ItemKind::Live { hit, .. } => Some(match &hit.known {
            Some(known) => known.state.liked,
            None => hit.track.liked.unwrap_or(false),
        }),
        _ => None,
    }
}

fn artists_line(artists: &[ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
