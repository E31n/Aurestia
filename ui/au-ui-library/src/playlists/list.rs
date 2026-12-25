//! The list of playlists and the "Liked songs" entry.

use au_contracts::engine::{Intent, PlaylistIntent, Query, QueryResult, TrackFilter, TrackSort};
use au_contracts::ids::PlaylistId;
use au_contracts::model::Playlist;
use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, field, field_state, skeleton};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, ClickEvent, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled, Subscription, Task, TestSupportExt as _, UniformListScrollHandle,
    Window, div, px, uniform_list,
};

use crate::tracks::ui::{FocusPool, Load, page_header};

pub(super) fn open(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    if route.text.as_deref() == Some(crate::smart::PAGE) {
        return crate::smart::open(ui, window, cx);
    }
    let input = field_state(t!("playlists.name-placeholder"), window, cx);
    cx.new(|cx| PlaylistsView::new(ui, input, cx)).into()
}

#[derive(Clone, Copy)]
pub(super) enum Editor {
    New,
    Rename(PlaylistId),
}

pub(super) struct PlaylistsView {
    pub(super) ui: UiCx,
    pub(super) input: Entity<InputState>,
    pub(super) editor: Option<Editor>,
    pub(super) playlists: Load<Vec<Playlist>>,
    pub(super) liked_total: Option<u32>,
    revision: u64,
    generation: u64,
    scroll: UniformListScrollHandle,
    pub(super) focus: FocusPool,
    _task: Option<Task<()>>,
    _input: Subscription,
}

impl PlaylistsView {
    fn new(ui: UiCx, input: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        let revision = ui.engine.slices().library.borrow().revision;
        let events = cx.subscribe(&input, |view: &mut Self, _input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.save_editor(cx);
            }
        });
        let mut view = Self {
            ui,
            input,
            editor: None,
            playlists: Load::Loading,
            liked_total: None,
            revision,
            generation: 0,
            scroll: UniformListScrollHandle::new(),
            focus: FocusPool::default(),
            _task: None,
            _input: events,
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
            let lists = engine.query(Query::Playlists).await;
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
                view.playlists = match lists {
                    Ok(QueryResult::Playlists(list)) => Load::Ready(list),
                    _ => Load::Ready(Vec::new()),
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

    fn begin_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.set_value("", window, cx));
        let handle = self.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        self.editor = Some(Editor::New);
        cx.notify();
    }

    fn save_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor else {
            return;
        };
        let value = self.input.read(cx).value().to_string();
        let name = value.trim().to_string();
        if name.is_empty() {
            self.editor = Some(editor);
            cx.notify();
            return;
        }
        self.editor = None;
        match editor {
            Editor::New => self.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Create {
                name,
                what: None,
                source: None,
            })),
            Editor::Rename(id) => self
                .ui
                .engine
                .dispatch(Intent::Playlist(PlaylistIntent::Rename { id, name })),
        }
        cx.notify();
    }

    fn cancel_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        cx.notify();
    }
}

impl Render for PlaylistsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = match &self.playlists {
            Load::Ready(list) => list.len(),
            _ => 0,
        };
        let rows = match &self.playlists {
            Load::Ready(list) => 1 + list.len() + usize::from(list.is_empty()),
            _ => 0,
        };
        if rows > 0 {
            self.focus.ensure(rows, cx);
        }
        let new_button = button("playlist-new", t!("playlists.new-playlist"))
            .primary()
            .icon(IconName::Add)
            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| view.begin_create(window, cx)));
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
        let heading = if window.viewport_size().width < px(640.) {
            v_flex().items_start()
        } else {
            h_flex().items_end().justify_between()
        };
        let mut page = v_flex()
            .size_full()
            .gap_4()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(
                heading
                    .w_full()
                    .flex_shrink_0()
                    .gap_4()
                    .child(
                        div()
                            .min_w_0()
                            .child(page_header(t!("playlists.title"), t!("playlists.count", count = count))),
                    )
                    .child(actions),
            );
        if self.editor.is_some() {
            page = page.child(self.name_form(cx));
        }
        let body: AnyElement = match &self.playlists {
            Load::Loading => skeleton_rows().into_any_element(),
            Load::Ready(_) | Load::Missing => {
                let list = uniform_list(
                    "playlists-list",
                    rows,
                    cx.processor(
                        move |view: &mut PlaylistsView,
                              range: std::ops::Range<usize>,
                              window: &mut Window,
                              cx: &mut Context<PlaylistsView>| {
                            view.render_rows(range, window, cx)
                        },
                    ),
                )
                .size_full()
                .track_scroll(&self.scroll);
                div().size_full().relative().child(list).into_any_element()
            }
        };
        page.child(div().flex_1().min_h_0().w_full().relative().child(body))
    }
}

impl PlaylistsView {
    fn name_form(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .id("playlist-name-form")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(
                field(&self.input, t!("playlists.name-label"))
                    .id("playlist-name-input")
                    .w(px(280.0)),
            )
            .child(
                button("playlist-save", t!("playlists.save"))
                    .primary()
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.save_editor(cx))),
            )
            .child(
                button("playlist-cancel", t!("playlists.cancel"))
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.cancel_editor(cx))),
            )
            .into_any_element()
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
