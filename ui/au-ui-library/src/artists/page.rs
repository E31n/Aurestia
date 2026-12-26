//! One artist: top songs, albums and appearances.

use au_contracts::engine::{ArtistDetail, Intent, PlayTarget, Query, QueryResult, QueueIntent, Start};
use au_contracts::ids::ArtistId;
use au_contracts::model::Album;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state};
use au_ui_kit::cover::cover;
use au_ui_kit::{Nav, Tokens, UiCx, follow, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement, Render, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled, Task, TestSupportExt as _, Window, div, px, text,
};

use crate::tracks::ui::{FocusPool, Load, detail_loading, format_duration_ms, song_row};

pub(super) fn open(route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    let id = route.id.map(ArtistId);
    cx.new(|cx| ArtistView::new(ui, id, cx)).into()
}

struct ArtistView {
    ui: UiCx,
    id: Option<ArtistId>,
    state: Load<ArtistDetail>,
    revision: u64,
    top_focus: FocusPool,
    album_focus: FocusPool,
    appears_focus: FocusPool,
    _task: Option<Task<()>>,
}

impl ArtistView {
    fn new(ui: UiCx, id: Option<ArtistId>, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let state = if id.is_some() { Load::Loading } else { Load::Missing };
        let mut view = Self {
            ui,
            id,
            state,
            revision,
            top_focus: FocusPool::default(),
            album_focus: FocusPool::default(),
            appears_focus: FocusPool::default(),
            _task: None,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.id else {
            return;
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Artist { id }).await;
            let loaded = match answer {
                Ok(QueryResult::Artist(detail)) => Load::Ready(detail),
                Err(error) if error.code == au_contracts::error::ErrorCode::NotFound => Load::Missing,
                _ => Load::Failed,
            };
            let _ = view.update(cx, move |view, cx| {
                if view.id == Some(id) {
                    view.state = loaded;
                    cx.notify();
                }
            });
        });
        self._task = Some(task);
    }
}

impl Render for ArtistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let (top, albums, appears) = match &self.state {
            Load::Ready(detail) => (detail.top.len(), detail.albums.len(), detail.appears_on.len()),
            _ => (0, 0, 0),
        };
        self.top_focus.ensure(top, cx);
        self.album_focus.ensure(albums, cx);
        self.appears_focus.ensure(appears, cx);
        let body: AnyElement = match &self.state {
            Load::Loading => detail_loading(),
            Load::Failed => crate::page::retry("artist-retry", cx, |view, cx| {
                view.state = Load::Loading;
                view.load(cx);
            }),
            Load::Missing => div()
                .size_full()
                .child(empty_state(
                    IconName::UserSpeakRounded,
                    t!("library.artist-not-found-title"),
                    t!("library.artist-not-found-help"),
                ))
                .into_any_element(),
            Load::Ready(detail) => artist_page(
                &self.ui,
                &self.top_focus,
                &self.album_focus,
                &self.appears_focus,
                detail,
                &tokens,
            )
            .into_any_element(),
        };
        crate::page::page(window, &tokens).child(body)
    }
}

fn artist_page(
    ui: &UiCx,
    top_focus: &FocusPool,
    album_focus: &FocusPool,
    appears_focus: &FocusPool,
    detail: &ArtistDetail,
    tokens: &Tokens,
) -> impl IntoElement {
    let artist = &detail.artist;
    let artist_id = artist.id;
    let engine = ui.engine.clone();
    let play = button("artist-play", t!("library.play"))
        .primary()
        .icon(IconName::Play)
        .on_click(move |_, _, _| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Artist(artist_id),
                start: Start::First,
                shuffle: None,
            }));
        });
    let albums_count = t!("kit.albums", count = artist.album_count);
    let songs_count = t!("kit.songs", count = artist.track_count);
    let header = h_flex()
        .flex_shrink_0()
        .w_full()
        .gap_4()
        .child(cover(artist.cover, px(80.)).round(px(40.)))
        .child(div().flex_1().min_w_0().child(crate::page::header(
            SharedString::from(artist.name.clone()),
            text!(format!("{albums_count} · {songs_count}")),
            Some(play.into_any_element()),
            tokens,
        )));

    let top_content: AnyElement = if detail.top.is_empty() {
        hint(t!("library.no-top-songs"), tokens).into_any_element()
    } else {
        let mut rows = v_flex().w_full().gap_1();
        for (index, track) in detail.top.iter().enumerate() {
            let duration = format_duration_ms(u64::from(track.duration_ms));
            let engine = ui.engine.clone();
            let track_id = track.id;
            let play = move || {
                engine.dispatch(Intent::Queue(QueueIntent::Play {
                    what: PlayTarget::Artist(artist_id),
                    start: Start::Song { id: track_id },
                    shuffle: None,
                }));
            };
            rows = rows.child(song_row(
                ElementId::NamedInteger(format!("artist-track-{}", track.id.0).into(), index as u64),
                top_focus.get(index),
                (index + 1).to_string(),
                track.title.clone(),
                None,
                duration,
                play,
            ));
        }
        rows.into_any_element()
    };
    let top_section = v_flex()
        .id(("artist-section-panel", 0usize))
        .w_full()
        .gap_3()
        .items_start()
        .child(section_heading("artist-section", 0, t!("library.top-songs"), tokens))
        .child(top_content);

    let albums_content: AnyElement = if detail.albums.is_empty() {
        hint(t!("library.no-albums"), tokens).into_any_element()
    } else {
        let mut row = h_flex().w_full().gap_4().flex_wrap();
        for (index, album) in detail.albums.iter().enumerate() {
            let subtitle = album
                .year
                .map(|year| year.to_string())
                .or_else(|| album.artist.as_ref().map(|artist| artist.name.clone()))
                .unwrap_or_else(|| t!("library.various-artists").to_string());
            row = row.child(album_card(ui, album_focus, index, "artist-album", album, subtitle));
        }
        row.into_any_element()
    };
    let albums_section = v_flex()
        .id(("artist-section-panel", 1usize))
        .w_full()
        .gap_3()
        .items_start()
        .child(section_heading("artist-section", 1, t!("library.albums-title"), tokens))
        .child(albums_content);

    let appears_content: AnyElement = if detail.appears_on.is_empty() {
        hint(t!("library.no-appearances"), tokens).into_any_element()
    } else {
        let mut row = h_flex().w_full().gap_4().flex_wrap();
        for (index, album) in detail.appears_on.iter().enumerate() {
            let subtitle = album
                .artist
                .as_ref()
                .map(|artist| artist.name.clone())
                .unwrap_or_else(|| t!("library.various-artists").to_string());
            row = row.child(album_card(ui, appears_focus, index, "artist-appears", album, subtitle));
        }
        row.into_any_element()
    };
    let appears_section = v_flex()
        .id(("artist-section-panel", 2usize))
        .w_full()
        .gap_3()
        .items_start()
        .child(section_heading("artist-section", 2, t!("library.appears-on"), tokens))
        .child(appears_content);

    v_flex().size_full().gap_6().child(header).child(
        div()
            .id("artist-body")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .gap_6()
                    .p(px(2.0))
                    .child(top_section)
                    .child(albums_section)
                    .child(appears_section),
            ),
    )
}

fn section_heading(id: &'static str, index: usize, label: SharedString, tokens: &Tokens) -> impl IntoElement {
    div()
        .id((id, index))
        .text_size(px(20.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(tokens.ink)
        .child(text!(label))
}

fn hint(label: SharedString, tokens: &Tokens) -> impl IntoElement {
    div()
        .text_size(px(14.0))
        .text_color(tokens.ink_muted)
        .child(text!(label))
}

fn album_card(
    ui: &UiCx,
    focus: &FocusPool,
    index: usize,
    prefix: &'static str,
    album: &Album,
    subtitle: String,
) -> AlbumCard {
    AlbumCard {
        id: ElementId::NamedInteger(format!("{prefix}-{}", album.id.0).into(), index as u64),
        label: SharedString::from(format!("{} — {subtitle}", album.title)),
        focus: focus.get(index).clone(),
        cover: album.cover,
        title: SharedString::from(album.title.clone()),
        subtitle: SharedString::from(subtitle),
        nav: ui.nav.clone(),
        route: Route {
            kind: RouteKind::Album,
            id: Some(album.id.0),
            text: None,
        },
    }
}

#[derive(IntoElement)]
struct AlbumCard {
    id: ElementId,
    label: SharedString,
    focus: FocusHandle,
    cover: Option<au_contracts::ids::CoverId>,
    title: SharedString,
    subtitle: SharedString,
    nav: Nav,
    route: Route,
}

impl RenderOnce for AlbumCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let focus = self.focus;
        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let click_nav = self.nav.clone();
        let key_nav = self.nav;
        let click_route = self.route.clone();
        let key_route = self.route;
        let mut card = div()
            .id(self.id)
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(self.label)
            .track_focus(&focus)
            .tab_index(0)
            .flex()
            .flex_col()
            .w(px(148.0))
            .p(px(4.0))
            .gap_1()
            .rounded(px(10.0))
            .hover(|style| style.bg(tokens.surface))
            .on_click(move |_, window, cx| {
                window.focus(&click_focus, cx);
                click_nav.go(click_route.clone(), cx);
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    key_nav.go(key_route.clone(), cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .child(cover(self.cover, px(140.0)))
            .child(div().w_full().truncate().text_size(px(14.0)).child(text!(self.title)))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(self.subtitle)),
            );
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            card = card.focus_ring_style(window, cx);
        }
        card
    }
}
