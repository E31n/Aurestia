//! The list of playlists and the "Liked songs" entry.

use au_contracts::engine::{Intent, PlayTarget, Query, QueryResult, QueueIntent, TrackFilter, TrackSort};
use au_contracts::model::Playlist;
use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state, skeleton};
use au_ui_kit::grid::CoverSelection;
use au_ui_kit::pagination::Pagination;
use au_ui_kit::playlist::Artwork;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Task, UniformListScrollHandle, Window, div,
    px, text, uniform_list,
};

use crate::tracks::ui::{FocusPool, Load};

pub(super) fn open(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    if route.text.as_deref() == Some(crate::smart::PAGE) {
        return crate::smart::open(ui, window, cx);
    }
    cx.new(|cx| PlaylistsView::new(ui, cx)).into()
}

pub(super) struct PlaylistsView {
    pub(super) ui: UiCx,
    pub(super) artwork: Artwork,
    pub(super) sources: super::sources::PlaylistSources,
    pub(super) playlists: Load<Vec<Playlist>>,
    pub(super) selection: CoverSelection,
    pub(super) liked_total: Option<u32>,
    page: usize,
    width: f32,
    revision: u64,
    generation: u64,
    scroll: UniformListScrollHandle,
    pub(super) focus: FocusPool,
    _task: Option<Task<()>>,
}

impl PlaylistsView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let mut view = Self {
            ui,
            artwork: Artwork::default(),
            sources: Default::default(),
            playlists: Load::Loading,
            selection: Default::default(),
            liked_total: None,
            page: 0,
            width: 0.,
            revision,
            generation: 0,
            scroll: UniformListScrollHandle::new(),
            focus: FocusPool::default(),
            _task: None,
        };
        let slice = view.ui.engine.slices().library.clone();
        follow(&slice, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                view.load(cx);
            }
        });
        follow(&view.ui.engine.slices().sources, cx, |_, _, _| {});
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.sources.clear();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let lists = engine.query(Query::Playlists).await;
            let artwork = match &lists {
                Ok(QueryResult::Playlists(lists)) => {
                    Artwork::load(engine.as_ref(), lists.iter().map(|list| list.id)).await
                }
                _ => Artwork::default(),
            };
            let sources = super::sources::load(engine.as_ref()).await;
            let liked = engine
                .query(Query::Tracks {
                    filter: TrackFilter::Liked,
                    sort: TrackSort::default(),
                    offset: 0,
                    limit: 1,
                })
                .await;
            let _ = view.update(cx, move |view, cx| {
                if view.generation != generation {
                    return;
                }
                view.artwork = artwork;
                view.sources = sources;
                // A reload can reorder or remove the playlists referenced by selection indices.
                view.selection = Default::default();
                view.playlists = match lists {
                    Ok(QueryResult::Playlists(list)) => {
                        let page = Pagination::new(view.page, list.len() + 1);
                        if view.page != page.index() {
                            view.change_page(page.index(), cx);
                        }
                        Load::Ready(list)
                    }
                    _ => Load::Failed,
                };
                view.liked_total = match liked {
                    Ok(QueryResult::Tracks(page)) => Some(page.total),
                    _ => None,
                };
                cx.notify();
            });
        });
        self._task = Some(task);
    }

    fn change_page(&mut self, index: usize, cx: &mut Context<Self>) {
        self.page = index;
        self.selection = Default::default();
        self.scroll.scroll_to_item(0, gpui_kit::ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn pagination(&self, playlists: usize) -> Pagination {
        // The built-in Liked tile occupies slot zero.
        Pagination::new(self.page, playlists + 1)
    }
}

impl Render for PlaylistsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = match &self.playlists {
            Load::Ready(list) => list.len(),
            _ => 0,
        };
        let (columns, size) = crate::page::grid_size(self.width, 180.);
        let pagination = self.pagination(count);
        let rows = pagination.range().len().div_ceil(columns);
        self.focus.ensure(pagination.range().len(), cx);
        let new_button = button("playlist-new", t!("playlists.new-playlist"))
            .primary()
            .icon(IconName::Add)
            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                au_ui_kit::track_list::open_playlist_creator(None, None, view.ui.clone(), window, cx);
            }));
        let ui = self.ui.clone();
        let smart =
            button("playlist-new-smart", t!("smart.new")).on_click(move |_, _, cx| crate::smart::show(&ui, None, cx));
        let actions = h_flex().flex_wrap().gap_2().child(new_button).child(smart);
        #[cfg(not(target_family = "wasm"))]
        let actions = {
            let ui = self.ui.clone();
            actions.child(
                button("playlist-import", t!("playlists.import"))
                    .on_click(move |_, window, cx| super::m3u::import(&ui, window, cx)),
            )
        };
        let actions = if self.selection.indices().is_empty() {
            actions
        } else {
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(
                    button("playlists-enqueue", t!("kit.menu-add-to-queue"))
                        .primary()
                        .icon(IconName::ListArrowDown)
                        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                            if let Load::Ready(lists) = &view.playlists {
                                for &index in view.selection.indices() {
                                    let what = if index == 0 {
                                        PlayTarget::Liked
                                    } else {
                                        PlayTarget::Playlist(lists[index - 1].id)
                                    };
                                    view.ui.engine.dispatch(Intent::Queue(QueueIntent::Append { what }));
                                }
                            }
                            view.selection = Default::default();
                            cx.notify();
                        })),
                )
                .child(
                    button("playlists-clear", t!("playlists.clear-selection")).on_click(cx.listener(
                        |view, _: &ClickEvent, _, cx| {
                            view.selection = Default::default();
                            cx.notify();
                        },
                    )),
                )
        };
        let page = crate::page::page(window, &tokens).child(crate::page::header(
            t!("playlists.title"),
            text!(if matches!(self.playlists, Load::Ready(_)) {
                t!("playlists.count", count = count)
            } else {
                gpui_kit::SharedString::default()
            }),
            Some(actions.max_w_full().into_any_element()),
            &tokens,
        ));
        let body: AnyElement = match &self.playlists {
            Load::Loading => skeleton_rows().into_any_element(),
            Load::Missing | Load::Failed => empty_state(
                IconName::DangerTriangle,
                t!("playlists.load-failed"),
                t!("playlists.load-help"),
            )
            .action(button("playlists-retry", t!("downloads.retry")).on_click(cx.listener(
                |view, _: &ClickEvent, _, cx| {
                    view.playlists = Load::Loading;
                    view.load(cx);
                    cx.notify();
                },
            )))
            .into_any_element(),
            Load::Ready(lists) if lists.is_empty() => {
                let liked = self.liked_row(size, &tokens, window, cx);
                let create = button("playlists-start", t!("playlists.empty-action")).on_click({
                    let nav = self.ui.nav.clone();
                    move |_, _, cx| {
                        nav.go(
                            Route {
                                kind: au_contracts::nav::RouteKind::Tracks,
                                id: None,
                                text: None,
                            },
                            cx,
                        )
                    }
                });
                let hint = empty_state(
                    IconName::Playlist2,
                    t!("playlists.no-playlists-title"),
                    t!("playlists.no-playlists-help"),
                )
                .action(create);
                let layout = if crate::page::narrow(window) {
                    v_flex().items_center()
                } else {
                    h_flex().items_start()
                };
                div()
                    .id("playlists-empty")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        layout
                            .w_full()
                            .gap_4()
                            .child(liked)
                            .child(div().flex_1().min_w_0().min_h(px(220.)).child(hint)),
                    )
                    .into_any_element()
            }
            Load::Ready(_) => {
                let list = uniform_list(
                    "playlists-list",
                    rows,
                    cx.processor(
                        move |view: &mut PlaylistsView,
                              range: std::ops::Range<usize>,
                              window: &mut Window,
                              cx: &mut Context<PlaylistsView>| {
                            view.render_rows(range, columns, size, window, cx)
                        },
                    ),
                )
                .size_full()
                .track_scroll(&self.scroll);
                pagination.wrap(
                    div().size_full().relative().child(list),
                    &cx.entity(),
                    Self::change_page,
                )
            }
        };
        page.child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .child(crate::page::measure_width(self.width, cx, |view, width| {
                    view.width = width
                }))
                .child(body),
        )
    }
}

fn skeleton_rows() -> impl IntoElement {
    v_flex().w_full().gap_2().children((0..5).map(|_| {
        h_flex()
            .w_full()
            .h(px(64.0))
            .items_center()
            .gap_4()
            .px(px(8.0))
            .child(skeleton(px(48.0), px(48.0)))
            .child(
                v_flex()
                    .gap_1()
                    .child(skeleton(px(180.0), px(12.0)))
                    .child(skeleton(px(120.0), px(10.0))),
            )
    }))
}
