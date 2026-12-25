//! Liked songs: a plain song list of everything with a heart.

use au_contracts::engine::{
    DownloadIntent, Intent, PlayTarget, Query, QueryResult, QueueIntent, ShuffleMode, Start, TrackFilter, TrackSort,
};
use au_contracts::nav::Route;
use au_ui_kit::controls::{
    ButtonVariants as _, DropdownMenu as _, IconName, button, empty_state, icon_button, menu_item,
};
use au_ui_kit::track_list::{Column, TrackList, TrackSource};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, FontWeight, IntoElement, ParentElement as _,
    Render, SharedString, Styled, Task, Window, div, px, text,
};

use crate::tracks::ui::format_duration_ms;

use super::common::{cover_and_info, heart_tile};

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
        let engine = self.ui.engine.clone();
        let play = button("liked-play", t!("library.play"))
            .primary()
            .icon(IconName::Play)
            .on_click(move |_: &ClickEvent, _, _| {
                engine.dispatch(Intent::Queue(QueueIntent::Play {
                    what: PlayTarget::Liked,
                    start: Start::First,
                    shuffle: None,
                }));
            });
        let engine = self.ui.engine.clone();
        let shuffle = button("liked-shuffle", t!("library.shuffle"))
            .icon(IconName::Shuffle)
            .on_click(move |_: &ClickEvent, _, _| {
                engine.dispatch(Intent::Queue(QueueIntent::Play {
                    what: PlayTarget::Liked,
                    start: Start::First,
                    shuffle: Some(ShuffleMode::Tracks),
                }));
            });
        let engine = self.ui.engine.clone();
        let quality = self.ui.engine.slices().settings.borrow().downloads_quality();
        let more =
            icon_button("liked-more", IconName::MenuDots, t!("playlists.more")).dropdown_menu(move |menu, _, _| {
                let engine_next = engine.clone();
                let engine_append = engine.clone();
                let engine_download = engine.clone();
                menu.item(menu_item(
                    t!("kit.menu-play-next"),
                    IconName::ListArrowUp,
                    move |_, _| {
                        engine_next.dispatch(Intent::Queue(QueueIntent::PlayNext {
                            what: PlayTarget::Liked,
                        }));
                    },
                ))
                .item(menu_item(
                    t!("kit.menu-add-to-queue"),
                    IconName::ListArrowDown,
                    move |_, _| {
                        engine_append.dispatch(Intent::Queue(QueueIntent::Append {
                            what: PlayTarget::Liked,
                        }));
                    },
                ))
                .separator()
                .item(menu_item(
                    t!("kit.menu-download"),
                    IconName::CloudDownload,
                    move |_, _| {
                        engine_download.dispatch(Intent::Download(DownloadIntent::Add {
                            what: PlayTarget::Liked,
                            quality,
                        }));
                    },
                ))
            });

        let mut info = v_flex().min_w_0().gap_2();
        if narrow {
            info = info.w_full();
        } else {
            info = info.flex_1();
        }
        let info = info
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("playlists.liked-songs"))),
            )
            .child(
                div()
                    .text_size(px(14.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(SharedString::from(meta))),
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
            )
            .into_any_element();
        cover_and_info(heart_tile(px(232.0), tokens), info, narrow)
    }
}

impl Render for LikedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let narrow = f32::from(window.viewport_size().width) < 560.0;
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
                .child(TrackList::new(
                    TrackSource::new("liked", TrackFilter::Liked),
                    Column::ALL.to_vec(),
                    &self.ui,
                ))
                .into_any_element()
        };
        v_flex()
            .size_full()
            .gap_6()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(self.header(&tokens, narrow))
            .child(div().flex_1().min_h_0().w_full().relative().child(body))
    }
}
