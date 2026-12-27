//! Liked songs: a plain song list of everything with a heart.

use au_contracts::engine::{PlayTarget, Query, QueryResult, TrackFilter, TrackSort};
use au_contracts::nav::Route;
use au_ui_kit::controls::{IconName, empty_state};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, FontWeight, IntoElement, ParentElement as _, Render,
    SharedString, Styled, Task, Window, div, px, text,
};

use crate::tracks::ui::format_duration_ms;

use super::common::heart_tile;

pub(super) fn open(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| LikedView::new(ui, cx)).into()
}

struct LikedView {
    ui: UiCx,
    total: Option<u32>,
    duration_ms: Option<u64>,
    loaded: bool,
    revision: u64,
    generation: u64,
    _task: Option<Task<()>>,
}

impl LikedView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let mut view = Self {
            ui,
            total: None,
            duration_ms: None,
            loaded: false,
            revision,
            generation: 0,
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
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine
                .query(Query::Tracks {
                    filter: TrackFilter::Liked,
                    sort: TrackSort::default(),
                    offset: 0,
                    limit: 500,
                })
                .await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.loaded = true;
                if let Ok(QueryResult::Tracks(page)) = answer {
                    view.total = Some(page.total);
                    let listed = page.items.len() as u32;
                    view.duration_ms = if page.total <= listed {
                        Some(page.items.iter().map(|track| u64::from(track.duration_ms)).sum())
                    } else {
                        None
                    };
                }
                cx.notify();
            });
        });
        self._task = Some(task);
    }

    fn header(&self, tokens: &Tokens, narrow: bool) -> AnyElement {
        let songs = self.total.map(|total| t!("kit.songs", count = total).to_string());
        let meta = match (songs, self.duration_ms) {
            (Some(songs), Some(ms)) => format!("{songs} · {}", format_duration_ms(ms)),
            (Some(songs), None) => songs,
            (None, _) => String::new(),
        };
        let actions = crate::detail::playback_actions("liked", &self.ui, &PlayTarget::Liked)
            .child(crate::detail::more("liked-more".into(), &self.ui, PlayTarget::Liked));

        let info = v_flex().min_w_0().flex_1().gap(px(8.));
        let info = info
            .child(
                div()
                    .text_size(px(if narrow { 22. } else { 28. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("playlists.liked-songs"))),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(SharedString::from(meta))),
            )
            .child(actions)
            .into_any_element();
        crate::detail::cover_and_info(heart_tile(crate::detail::art_size(narrow), tokens), info, narrow)
    }
}

impl Render for LikedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let narrow = crate::page::narrow(window);
        let empty = self.loaded && self.total == Some(0);
        let body: AnyElement = if empty {
            empty_state(
                IconName::Heart,
                t!("playlists.liked-empty-title"),
                t!("playlists.liked-empty-help"),
            )
            .into_any_element()
        } else {
            div()
                .size_full()
                .child(crate::tracks::song_list(
                    &self.ui,
                    "liked".into(),
                    TrackFilter::Liked,
                    "liked",
                    narrow,
                ))
                .into_any_element()
        };
        crate::page::page(window, &tokens)
            .child(self.header(&tokens, narrow))
            .child(div().flex_1().min_h_0().w_full().relative().child(body))
    }
}
