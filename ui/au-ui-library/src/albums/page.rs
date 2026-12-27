//! Album metadata and disc-grouped songs.
use au_contracts::engine::{PlayTarget, Query, QueryResult};
use au_contracts::ids::AlbumId;
use au_contracts::model::Album;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Task, Window, div, px, text,
};

use crate::tracks::detail::SongTable;
use crate::tracks::ui::{Load, detail_loading, format_duration_ms};

pub(super) fn open(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let id = route.id.map(AlbumId);
    cx.new(|cx| AlbumView::new(ui, id, window, cx)).into()
}

struct AlbumView {
    ui: UiCx,
    id: Option<AlbumId>,
    state: Load<Album>,
    revision: u64,
    table: Entity<SongTable>,
    _task: Option<Task<()>>,
}

impl AlbumView {
    fn new(ui: UiCx, id: Option<AlbumId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let state = if id.is_some() { Load::Loading } else { Load::Missing };
        let mut view = Self {
            table: SongTable::new(ui.clone(), window, cx),
            ui,
            id,
            state,
            revision,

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
            let answer = engine.query(Query::Album { id }).await;
            let loaded = match answer {
                Ok(QueryResult::Album(detail)) => Load::Ready(detail),
                Err(error) if error.code == au_contracts::error::ErrorCode::NotFound => Load::Missing,
                _ => Load::Failed,
            };
            let _ = view.update(cx, move |view, cx| {
                if view.id == Some(id) {
                    view.state = match loaded {
                        Load::Ready(mut detail) => {
                            let count = detail.discs.iter().map(Vec::len).sum::<usize>();
                            let duration = detail
                                .discs
                                .iter()
                                .flatten()
                                .map(|song| u64::from(song.duration_ms))
                                .sum::<u64>();
                            if count > 0 {
                                detail.album.track_count = count as u32;
                            }
                            if duration > 0 {
                                detail.album.duration_ms = duration;
                            }
                            view.table
                                .update(cx, |table, cx| table.set(PlayTarget::Album(id), detail.discs, cx));
                            Load::Ready(detail.album)
                        }
                        Load::Missing => Load::Missing,
                        _ => Load::Failed,
                    };
                    cx.notify();
                }
            });
        });
        self._task = Some(task);
    }
}

impl Render for AlbumView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let narrow = crate::page::narrow(window);
        let body: AnyElement = match &self.state {
            Load::Loading => detail_loading(),
            Load::Failed => crate::page::retry("album-retry", cx, |view, cx| {
                view.state = Load::Loading;
                view.load(cx);
            }),
            Load::Missing => div()
                .size_full()
                .child(empty_state(
                    IconName::Vinyl,
                    t!("library.album-not-found-title"),
                    t!("library.album-not-found-help"),
                ))
                .into_any_element(),
            Load::Ready(album) => {
                let header = album_header(&self.ui, album, narrow, &tokens);
                let list = self.table.clone();
                v_flex()
                    .size_full()
                    .gap(px(16.))
                    .child(header)
                    .child(div().relative().flex_1().min_h_0().w_full().child(list))
                    .into_any_element()
            }
        };
        crate::page::page(window, &tokens).child(body)
    }
}

fn album_header(ui: &UiCx, album: &Album, narrow: bool, tokens: &Tokens) -> AnyElement {
    let album_id = album.id;
    let songs = t!("kit.songs", count = album.track_count);
    let length_text = format_duration_ms(album.duration_ms);
    let meta = match album.year {
        Some(year) => format!("{year} · {songs} · {length_text}"),
        None => format!("{songs} · {length_text}"),
    };

    let artist: AnyElement = match &album.artist {
        Some(artist) => {
            let nav = ui.nav.clone();
            let artist_id = artist.id;
            button("album-artist", SharedString::from(artist.name.clone()))
                .link()
                .max_w_full()
                .on_click(move |_, _, cx| {
                    nav.go(
                        Route {
                            kind: RouteKind::Artist,
                            id: Some(artist_id.0),
                            text: None,
                        },
                        cx,
                    );
                })
                .into_any_element()
        }
        None => {
            let name = if album.compilation {
                t!("library.various-artists")
            } else {
                t!("kit.unknown-artist")
            };
            div()
                .text_size(px(14.0))
                .text_color(tokens.ink_muted)
                .child(text!(name))
                .into_any_element()
        }
    };

    crate::detail::header(
        ui,
        PlayTarget::Album(album_id),
        album.cover,
        album.title.clone().into(),
        Some(artist),
        meta.into(),
        narrow,
    )
}
