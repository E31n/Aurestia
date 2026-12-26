//! One album: its cover and facts, then the songs grouped by disc.

use std::collections::BTreeMap;
use std::ops::Range;

use au_contracts::engine::{
    AlbumDetail, DownloadIntent, Intent, PlayTarget, Query, QueryResult, QueueIntent, ShuffleMode, Start,
};
use au_contracts::ids::AlbumId;
use au_contracts::model::Album;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants as _, DropdownMenu as _, IconName, button, empty_state, icon_button, menu_item,
};
use au_ui_kit::cover::cover;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, ElementId, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement, Render, SharedString, Styled, Task, Window, div, px, text, uniform_list,
};

use crate::tracks::ui::{Load, artists_line, detail_loading, format_duration_ms, song_row};

pub(super) fn open(route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    let id = route.id.map(AlbumId);
    cx.new(|cx| AlbumView::new(ui, id, cx)).into()
}

/// A disc's first row is its heading on multi-disc albums. Keep one
/// offset per disc so scrolling never needs to flatten or scan the songs.
struct AlbumContents {
    detail: AlbumDetail,
    starts: Vec<usize>,
    rows: usize,
}

impl AlbumContents {
    fn new(mut detail: AlbumDetail) -> Self {
        let mut starts = Vec::with_capacity(detail.discs.len());
        let heading = usize::from(detail.discs.len() > 1);
        let mut songs = 0;
        let mut duration = 0;
        for disc in &detail.discs {
            starts.push(songs + starts.len() * heading);
            songs += disc.len();
            duration += disc.iter().map(|track| u64::from(track.duration_ms)).sum::<u64>();
        }
        if songs > 0 {
            detail.album.track_count = songs as u32;
        }
        if duration > 0 {
            detail.album.duration_ms = duration;
        }
        let rows = if songs == 0 { 0 } else { songs + starts.len() * heading };
        Self { detail, starts, rows }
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
                    .gap_6()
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

    let engine = ui.engine.clone();
    let play = button("album-play", t!("library.play"))
        .primary()
        .icon(IconName::Play)
        .on_click(move |_, _, _| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Album(album_id),
                start: Start::First,
                shuffle: None,
            }));
        });
    let engine = ui.engine.clone();
    let shuffle = button("album-shuffle", t!("library.shuffle"))
        .icon(IconName::Shuffle)
        .on_click(move |_, _, _| {
            engine.dispatch(Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Album(album_id),
                start: Start::First,
                shuffle: Some(ShuffleMode::Tracks),
            }));
        });
    let more = album_more(ui, album_id);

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

    let mut info = v_flex().min_w_0().gap_2();
    if narrow {
        info = info.w_full();
    } else {
        info = info.flex_1();
    }
    let info = info
        .child(
            div()
                .truncate()
                .text_size(px(28.0))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(SharedString::from(album.title.clone()))),
        )
        .child(div().flex().child(artist)) // else the button fills the line and centres its text
        .child(
            div()
                .text_size(px(14.0))
                .text_color(tokens.ink_muted)
                .child(text!(meta)),
        )
        .child(
            h_flex()
                .pt_2()
                .gap_2()
                .flex_wrap()
                .items_center()
                .child(play)
                .child(shuffle)
                .child(more),
        );

    if narrow {
        v_flex()
            .w_full()
            .flex_shrink_0()
            .items_start()
            .gap_4()
            .child(cover(album.cover, px(112.0)))
            .child(info)
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .flex_shrink_0()
            .items_start()
            .gap_6()
            .child(cover(album.cover, px(232.0)))
            .child(info)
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
        let tokens = *Tokens::get(cx);
        let headings = usize::from(contents.starts.len() > 1);
        if range.len() > 1 {
            self.focus.retain(|row, _| range.contains(row));
        }
        let mut rows = Vec::with_capacity(range.len());
        for row in range {
            let disc_index = contents.starts.partition_point(|&start| start <= row) - 1;
            let within = row - contents.starts[disc_index];
            if headings == 1 && within == 0 {
                rows.push(
                    div()
                        .id(("album-disc", disc_index))
                        .w_full()
                        .h(px(44.))
                        .flex()
                        .items_center()
                        .px(px(8.0))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.ink_muted)
                        .child(text!(t!("library.disc", number = disc_index + 1)))
                        .into_any_element(),
                );
                continue;
            }
            let track = &contents.detail.discs[disc_index][within - headings];
            let index = row - (disc_index + 1) * headings;
            let number = track
                .track_no
                .map(|number| number.to_string())
                .unwrap_or_else(|| (index + 1).to_string());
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
                .into_any_element(),
            );
        }
        rows
    }
}

fn album_more(ui: &UiCx, album_id: AlbumId) -> impl IntoElement {
    let quality = ui.engine.slices().settings.borrow().downloads_quality();
    let engine = ui.engine.clone();
    icon_button("album-more", IconName::MenuDots, t!("kit.more")).dropdown_menu(move |menu, window, _| {
        let menu = au_ui_kit::controls::popup_menu(menu, window);
        let engine_next = engine.clone();
        let engine_queue = engine.clone();
        let engine_download = engine.clone();
        menu.item(menu_item(
            t!("kit.menu-play-next"),
            IconName::ListArrowUp,
            move |_, _| {
                engine_next.dispatch(Intent::Queue(QueueIntent::PlayNext {
                    what: PlayTarget::Album(album_id),
                }));
            },
        ))
        .item(menu_item(
            t!("kit.menu-add-to-queue"),
            IconName::ListArrowDown,
            move |_, _| {
                engine_queue.dispatch(Intent::Queue(QueueIntent::Append {
                    what: PlayTarget::Album(album_id),
                }));
            },
        ))
        .separator()
        .item(menu_item(
            t!("kit.menu-download"),
            IconName::CloudDownload,
            move |_, _| {
                engine_download.dispatch(Intent::Download(DownloadIntent::Add {
                    what: PlayTarget::Album(album_id),
                    quality,
                }));
            },
        ))
    })
}
