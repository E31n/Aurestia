//! Search results: the library at once, then each live source as it answers.

mod cover;
mod error;
mod highlight;
mod logic;
mod menu;
mod model;
mod render;
mod rows;

use std::rc::Rc;
use std::time::Duration;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx, follow, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Subscription, Task,
    UniformListScrollHandle, Window,
};

pub(crate) use self::error::error_text;
use self::model::{ItemKey, LibraryState, LiveSection, PendingSeek, Row};

/// How many results each part of the search asks for.
pub const SEARCH_LIMIT: u32 = 100;
const DEBOUNCE: Duration = Duration::from_millis(40);

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Search, |route, ui, window, cx| {
        SearchView::new(route, ui, window, cx).into()
    });
}

pub(super) struct SearchView {
    pub(super) ui: UiCx,
    pub(super) input: Entity<InputState>,
    pub(super) text: String,
    pub(super) requested: String,
    pub(super) debounce: Option<Task<()>>,
    pub(super) debouncing: bool,
    pub(super) generation: u64,
    pub(super) library: LibraryState,
    pub(super) live: Vec<LiveSection>,
    pub(super) rows: Rc<Vec<Row>>,
    pub(super) selectable: Vec<ItemKey>,
    pub(super) selected: Option<ItemKey>,
    pub(super) focus: FocusHandle,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) pending_seek: Option<PendingSeek>,
    _input: Subscription,
    _keys: Subscription,
}

impl SearchView {
    fn new(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> Entity<Self> {
        let initial = route.text.unwrap_or_default();
        let handle = window.window_handle();
        cx.new(|cx| {
            let input_text = initial.clone();
            let input = cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(t!("find.search-placeholder"));
                if !input_text.is_empty() {
                    state.set_value(input_text, window, cx);
                }
                state
            });
            let input_focus = input.focus_handle(cx);
            let results_focus = cx.focus_handle().tab_stop(true);
            let input_events = cx.subscribe_in(
                &input,
                window,
                |view: &mut SearchView,
                 input: &Entity<InputState>,
                 event: &InputEvent,
                 _window: &mut Window,
                 cx: &mut Context<SearchView>| {
                    if matches!(event, InputEvent::Change) {
                        let text = input.read(cx).value().to_string();
                        view.text_changed(text, cx);
                    }
                },
            );
            let keys_weak = cx.weak_entity();
            let keys_input = input_focus;
            let keys_results = results_focus.clone();
            let keys = cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() != handle {
                    return;
                }
                if !(keys_input.is_focused(window) || keys_results.is_focused(window)) {
                    return;
                }
                let stroke = &event.keystroke;
                if stroke.modifiers.modified() {
                    return;
                }
                let key = stroke.key.as_str();
                if !matches!(key, "down" | "up" | "enter") {
                    return;
                }
                let handled = keys_weak
                    .update(cx, |view, cx| match key {
                        "down" => view.move_selection(1, cx),
                        "up" => view.move_selection(-1, cx),
                        "enter" => view.activate_selected(cx),
                        _ => false,
                    })
                    .unwrap_or(false);
                if handled {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let mut view = Self {
                ui,
                input,
                text: initial,
                requested: String::new(),
                debounce: None,
                debouncing: false,
                generation: 0,
                library: LibraryState::default(),
                live: Vec::new(),
                rows: Rc::new(Vec::new()),
                selectable: Vec::new(),
                selected: None,
                focus: results_focus,
                scroll: UniformListScrollHandle::new(),
                pending_seek: None,
                _input: input_events,
                _keys: keys,
            };
            follow(
                &view.ui.engine.slices().sources,
                cx,
                |view: &mut SearchView, slice, cx| view.sync_sources(slice.as_ref(), cx),
            );
            follow(
                &view.ui.engine.slices().playback,
                cx,
                |view: &mut SearchView, slice, cx| view.playback_changed(slice.as_ref(), cx),
            );
            let sources = view.ui.engine.slices().sources.borrow().clone();
            view.sync_sources(sources.as_ref(), cx);
            if !view.text.trim().is_empty() {
                view.schedule_query(cx);
            }
            view
        })
    }
}
