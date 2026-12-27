//! A bounded preview. The full, paged lists live in the other sections.

use au_contracts::engine::{ArtistDetail, Intent, PlayTarget, QueueIntent, Start};
use au_contracts::model::Album;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{IconName, icon_button};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px, text,
};

use crate::tracks::ui::{FocusPool, format_duration_ms, song_row};

const PREVIEW: usize = 4;

#[derive(Default)]
pub(super) struct Overview {
    top: FocusPool,
    albums: FocusPool,
    appearances: FocusPool,
}

impl Overview {
    pub(super) fn ensure(&mut self, detail: &ArtistDetail, cx: &App) {
        self.top.ensure(detail.top.len(), cx);
        self.albums.ensure(detail.albums.len().min(PREVIEW), cx);
        self.appearances.ensure(detail.appears_on.len().min(PREVIEW), cx);
    }

    pub(super) fn render(&self, ui: &UiCx, detail: &ArtistDetail, tokens: &Tokens, narrow: bool) -> AnyElement {
        let mut columns = div().flex().w_full().items_start().gap_4();
        let stacked = narrow || detail.top.is_empty() || (detail.albums.is_empty() && detail.appears_on.is_empty());
        if stacked {
            columns = columns.flex_col();
        }
        if !detail.top.is_empty() || detail.artist.track_count > 0 {
            let mut top = v_flex()
                .id(("artist-section-panel", 0usize))
                .min_w_0()
                .gap_2()
                .child(heading(0, t!("library.top-songs"), tokens));
            top = if stacked { top.w_full() } else { top.flex_1() };
            if detail.top.is_empty() {
                top = top.child(
                    div()
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("library.no-top-songs"))),
                );
            }
            for (index, track) in detail.top.iter().enumerate() {
                let engine = ui.engine.clone();
                let track_id = track.id;
                let artist_id = detail.artist.id;
                top = top.child(
                    song_row(
                        ElementId::NamedInteger(format!("artist-track-{}", track.id.0).into(), index as u64),
                        self.top.get(index),
                        (index + 1).to_string(),
                        track.title.clone(),
                        track.album.as_ref().map(|album| album.title.clone().into()),
                        format_duration_ms(u64::from(track.duration_ms)),
                        move || {
                            engine.dispatch(Intent::Queue(QueueIntent::Play {
                                what: PlayTarget::Artist(artist_id),
                                start: Start::Song { id: track_id },
                                shuffle: None,
                            }));
                        },
                    )
                    .actions(ui, track.id),
                );
            }
            columns = columns.child(top);
        }
        if !detail.albums.is_empty() || !detail.appears_on.is_empty() {
            let mut releases = v_flex().min_w_0().gap_4();
            releases = if stacked { releases.w_full() } else { releases.flex_1() };
            for (albums, focus, title, guest) in [
                (&detail.albums, &self.albums, t!("library.albums-title"), false),
                (&detail.appears_on, &self.appearances, t!("library.appears-on"), true),
            ] {
                if albums.is_empty() {
                    continue;
                }
                let section = if guest { 2 } else { 1 };
                let label = if albums.len() > PREVIEW {
                    format!("{title} ({})", albums.len()).into()
                } else {
                    title
                };
                let mut group = v_flex()
                    .id(("artist-section-panel", section))
                    .w_full()
                    .gap_2()
                    .child(heading(section, label, tokens));
                for (index, album) in albums.iter().take(PREVIEW).enumerate() {
                    group = group.child(AlbumCard {
                        ui: ui.clone(),
                        focus: focus.get(index).clone(),
                        album: album.clone(),
                        index,
                        guest,
                    });
                }
                releases = releases.child(group);
            }
            columns = columns.child(releases);
        }
        div()
            .id("artist-body")
            .relative()
            .size_full()
            .overflow_y_scroll()
            .child(columns)
            .into_any_element()
    }
}

fn heading(index: usize, label: SharedString, tokens: &Tokens) -> impl IntoElement + use<> {
    div()
        .id(("artist-section", index))
        .text_size(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink)
        .child(text!(label))
}

#[derive(IntoElement)]
struct AlbumCard {
    ui: UiCx,
    focus: FocusHandle,
    album: Album,
    index: usize,
    guest: bool,
}

impl RenderOnce for AlbumCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let album = self.album;
        let prefix = if self.guest { "artist-appears" } else { "artist-album" };
        let id = album.id;
        let route = Route {
            kind: RouteKind::Album,
            id: Some(id.0),
            text: None,
        };
        let mut meta = Vec::new();
        if self.guest {
            meta.push(
                album
                    .artist
                    .map(|artist| artist.name)
                    .unwrap_or_else(|| t!("library.various-artists").to_string()),
            );
        }
        if let Some(year) = album.year {
            meta.push(year.to_string());
        }
        meta.push(t!("kit.songs", count = album.track_count).to_string());
        let subtitle = meta.join(" · ");
        let play_label = format!("{} — {}", t!("library.play"), album.title);
        let nav = self.ui.nav.clone();
        let key_nav = nav.clone();
        let key_route = route.clone();
        let focus = self.focus.clone();
        let mut open = h_flex()
            .id(ElementId::NamedInteger(
                format!("{prefix}-{}", id.0).into(),
                self.index as u64,
            ))
            .test_support()
            .role(Role::Button)
            .aria_label(format!("{} — {subtitle}", album.title))
            .track_focus(&self.focus)
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .gap_3()
            .cursor_pointer()
            .rounded(px(8.))
            .child(cover(album.cover, px(52.)))
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(div().truncate().text_size(px(14.)).child(text!(album.title)))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(tokens.ink_muted)
                            .child(text!(subtitle)),
                    ),
            )
            .on_click(move |_, window, cx| {
                window.focus(&focus, cx);
                nav.go(route.clone(), cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space" | " ") {
                    key_nav.go(key_route.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        if self.focus.is_focused(window) && window.last_input_was_keyboard() {
            open = open.focus_ring_style(window, cx);
        }
        let engine = self.ui.engine.clone();
        let play =
            icon_button(("artist-release-play", id.0 as u64), IconName::Play, play_label).on_click(move |_, _, _| {
                engine.dispatch(Intent::Queue(QueueIntent::Play {
                    what: PlayTarget::Album(id),
                    start: Start::First,
                    shuffle: None,
                }));
            });
        let more = crate::detail::more(
            ("artist-release-more", id.0 as u64).into(),
            &self.ui,
            PlayTarget::Album(id),
        );
        h_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .p_1()
            .rounded(px(10.))
            .hover(|style| style.bg(tokens.hover))
            .child(open)
            .child(play)
            .child(more)
    }
}
