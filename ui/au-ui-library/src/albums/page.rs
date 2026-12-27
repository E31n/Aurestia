//! One album: its cover and facts, then the songs grouped by disc.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use au_contracts::engine::{AlbumDetail, Intent, PlayTarget, Query, QueryResult, QueueIntent, Start};
use au_contracts::ids::{AlbumId, TrackId};
use au_contracts::model::Album;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, icon_button};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, Styled, Task, Window, div, px, text, uniform_list,
};

use crate::tracks::ui::{Load, SONG_ROW_HEIGHT, artists_line, detail_loading, format_duration_ms, song_row};

pub(super) fn open(route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    let id = route.id.map(AlbumId);
    cx.new(|cx| AlbumView::new(ui, id, cx)).into()
}

/// A disc's first row is its heading on multi-disc albums.
struct DiscHeading {
    start: usize,
    number: usize,
    duration_ms: u64,
    ids: Rc<[TrackId]>,
}

struct AlbumContents {
    detail: AlbumDetail,
    headings: Vec<DiscHeading>,
    rows: usize,
}

impl AlbumContents {
    fn new(mut detail: AlbumDetail) -> Self {
        detail.discs.retain(|tracks| !tracks.is_empty());
        let mut headings = Vec::new();
        let mut songs = 0;
        let mut duration = 0;
        for (index, tracks) in detail.discs.iter().enumerate() {
            let duration_ms = tracks.iter().map(|track| u64::from(track.duration_ms)).sum::<u64>();
            if detail.discs.len() > 1 {
                // A partial library may have discs 1 and 3, or only some tracks of either.
                let number = tracks
                    .iter()
                    .find_map(|track| track.disc_no)
                    .map_or(index + 1, usize::from);
                headings.push(DiscHeading {
                    start: songs + index,
                    number,
                    duration_ms,
                    ids: tracks.iter().map(|track| track.id).collect(),
                });
            }
            songs += tracks.len();
            duration += duration_ms;
        }
        if songs > 0 {
            detail.album.track_count = songs as u32;
        }
        if duration > 0 {
            detail.album.duration_ms = duration;
        }
        let rows = songs + headings.len();
        Self { detail, headings, rows }
    }
}

/// Visible row indices include headings. Song identity uses album order,
/// while untagged song numbers restart at the beginning of each disc.
#[derive(Debug, PartialEq, Eq)]
enum Row {
    Heading(usize),
    Song { disc: usize, within: usize, index: usize },
}

fn row_at(headings: &[DiscHeading], row: usize) -> Row {
    if headings.is_empty() {
        return Row::Song {
            disc: 0,
            within: row,
            index: row,
        };
    }
    let disc = headings.partition_point(|heading| heading.start <= row) - 1;
    let start = headings[disc].start;
    if row == start {
        Row::Heading(disc)
    } else {
        Row::Song {
            disc,
            within: row - start - 1,
            index: row - disc - 1,
        }
    }
}

struct AlbumView {
    ui: UiCx,
    id: Option<AlbumId>,
    state: Load<AlbumContents>,
    revision: u64,
    focus: BTreeMap<usize, FocusHandle>,
    _task: Option<Task<()>>,
}

impl AlbumView {
    fn new(ui: UiCx, id: Option<AlbumId>, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let state = if id.is_some() { Load::Loading } else { Load::Missing };
        let mut view = Self {
            ui,
            id,
            state,
            revision,
            focus: BTreeMap::new(),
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
                Ok(QueryResult::Album(detail)) => Load::Ready(AlbumContents::new(detail)),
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
            Load::Ready(contents) => {
                let header = album_header(&self.ui, &contents.detail.album, narrow, &tokens);
                let list = if contents.rows == 0 {
                    empty_state(IconName::MusicNote, t!("kit.no-tracks-title"), t!("kit.no-tracks-help"))
                        .into_any_element()
                } else {
                    uniform_list(
                        "album-tracks",
                        contents.rows,
                        cx.processor(|view, range, _, cx| view.render_rows(range, cx)),
                    )
                    .size_full()
                    .into_any_element()
                };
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

impl DiscHeading {
    fn render(&self, index: usize, ui: &UiCx, tokens: &Tokens) -> AnyElement {
        let songs = t!("kit.songs", count = self.ids.len());
        let duration = format_duration_ms(self.duration_ms);
        let engine = ui.engine.clone();
        let ids = self.ids.clone();
        let play = icon_button(
            ("album-disc-play", index),
            IconName::Play,
            t!("library.play-disc", number = self.number),
        )
        .on_click(move |_, _, _| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(ids.to_vec()),
                start: Start::First,
                shuffle: None,
            }));
        });
        let more = crate::detail::more(
            ("album-disc-more", index).into(),
            ui,
            PlayTarget::Tracks(self.ids.to_vec()),
        );
        h_flex()
            .id(("album-disc", index))
            .w_full()
            .h(px(SONG_ROW_HEIGHT))
            .items_center()
            .gap_2()
            .px(px(12.))
            .border_b_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .child(text!(t!("library.disc", number = self.number))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(tokens.ink_muted)
                    .child(text!(format!("{songs} · {duration}"))),
            )
            .child(play)
            .child(more)
            .into_any_element()
    }
}

impl AlbumView {
    fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Load::Ready(contents) = &self.state else {
            return Vec::new();
        };
        let album = &contents.detail.album;
        let album_id = album.id;

        if range.len() > 1 {
            self.focus.retain(|row, _| range.contains(row));
        }
        let mut rows = Vec::with_capacity(range.len());
        for row in range {
            let (track, within, index) = match row_at(&contents.headings, row) {
                Row::Heading(disc) => {
                    rows.push(contents.headings[disc].render(disc, &self.ui, Tokens::get(cx)));
                    continue;
                }
                Row::Song { disc, within, index } => (&contents.detail.discs[disc][within], within, index),
            };
            let number = track
                .track_no
                .map(|number| number.to_string())
                .unwrap_or_else(|| (within + 1).to_string());
            let duration = format_duration_ms(u64::from(track.duration_ms));
            let show_artist = album.compilation
                || track
                    .artists
                    .iter()
                    .any(|artist| album.artist.as_ref().is_none_or(|main| main.id != artist.id));
            let row_artists = show_artist
                .then(|| artists_line(&track.artists))
                .filter(|name| !name.is_empty())
                .map(SharedString::from);
            let engine = self.ui.engine.clone();
            let track_id = track.id;
            let play = move || {
                engine.dispatch(Intent::Queue(QueueIntent::Play {
                    what: PlayTarget::Album(album_id),
                    start: Start::Song { id: track_id },
                    shuffle: None,
                }));
            };
            rows.push(
                song_row(
                    ElementId::NamedInteger(format!("album-track-{}", track.id.0).into(), index as u64),
                    self.focus.entry(row).or_insert_with(|| cx.focus_handle()),
                    number,
                    track.title.clone(),
                    row_artists,
                    duration,
                    play,
                )
                .actions(&self.ui, track.id)
                .into_any_element(),
            );
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_positions_restart_without_resetting_album_order() {
        let heading = |start, number| DiscHeading {
            start,
            number,
            duration_ms: 0,
            ids: Rc::default(),
        };
        let headings = [heading(0, 1), heading(3, 3)];
        assert_eq!(row_at(&headings, 3), Row::Heading(1));
        assert_eq!(
            row_at(&headings, 4),
            Row::Song {
                disc: 1,
                within: 0,
                index: 2
            }
        );
        assert_eq!(
            row_at(&[], 4),
            Row::Song {
                disc: 0,
                within: 4,
                index: 4
            }
        );
    }
}
