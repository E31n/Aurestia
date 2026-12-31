//! Search results: the library at once, then each live source as it answers.

mod cover;
mod error;
mod filter;
mod highlight;
mod idle;
mod item;
mod likes;
mod logic;
mod menu;
mod model;
mod recent;
mod render;
mod rows;

use std::rc::Rc;
use std::time::Duration;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx, follow, t, top_field};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Modifiers, Subscription, Task,
    UniformListScrollHandle, Window,
};

pub(crate) use self::error::error_text;
use self::filter::Filter;
use self::model::{ItemKey, LibraryState, LiveSection, Row};

/// How many results each part of the search asks for.
pub const SEARCH_LIMIT: u32 = 100;
const LIVE_DEBOUNCE: Duration = Duration::from_millis(300);

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Search, |route, ui, window, cx| {
        SearchView::new(route, ui, window, cx).into()
    });
}

struct SearchView {
    ui: UiCx,
    input: Entity<InputState>,
    text: String,
    requested: String,
    library_query: Option<Task<()>>,
    live_queries: std::collections::BTreeMap<au_contracts::ids::SourceId, Task<()>>,
    generation: u64,
    library: LibraryState,
    likes: likes::Likes,
    live: Vec<LiveSection>,
    filter: Filter,
    /// Texts searched for lately, newest first.
    recent: Vec<String>,
    preview: Option<Entity<crate::recent::Preview>>,
    rows: Rc<Vec<Row>>,
    selectable: Vec<ItemKey>,
    selected: Option<ItemKey>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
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
                let mut state = InputState::new(window, cx)
                    .placeholder(t!("find.search-placeholder"))
                    .clean_on_escape();
                if !input_text.is_empty() {
                    state.set_value(input_text, window, cx);
                }
                state
            });
            top_field::offer(&input, t!("find.search-label"), cx);
            // Later, because what opened this page may still move the focus.
            let field = input.clone();
            window.defer(cx, move |window, cx| {
                field.update(cx, |field, cx| field.focus(window, cx));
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
                if window.window_handle() != handle
                    || window.default_prevented()
                    || window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                    || au_ui_kit::player_keys::in_popup(event)
                {
                    return;
                }
                let here = keys_input.is_focused(window) || keys_results.is_focused(window);
                let stroke = &event.keystroke;
                let handled = keys_weak
                    .update(cx, |view, cx| match stroke.key.as_str() {
                        "f" if is_command(&stroke.modifiers) => {
                            // The shell resolves Ctrl+F, including a cleared or reassigned binding.
                            if stroke.modifiers.control
                                && Registry::get(cx).commands().iter().any(|cmd| cmd.id == "search")
                            {
                                return false;
                            }
                            let open = here || view.ui.nav.current(cx).kind == RouteKind::Search;
                            if open {
                                view.focus_field(window, cx);
                            }
                            open
                        }
                        _ if !here || stroke.modifiers.modified() => false,
                        "down" => view.move_selection(1, cx),
                        "up" => view.move_selection(-1, cx),
                        "enter" => {
                            view.remember(cx);
                            view.activate_selected(cx)
                        }
                        _ => false,
                    })
                    .unwrap_or(false);
                if handled {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
            let recent = recent::read(&ui.engine.slices().settings.borrow());
            let mut view = Self {
                ui,
                input,
                text: initial,
                requested: String::new(),
                library_query: None,
                live_queries: Default::default(),
                generation: 0,
                library: LibraryState::default(),
                likes: Default::default(),
                live: Vec::new(),
                filter: Filter::default(),
                recent,
                preview: None,
                rows: Rc::new(Vec::new()),
                selectable: Vec::new(),
                selected: None,
                focus: results_focus,
                scroll: UniformListScrollHandle::new(),
                _input: input_events,
                _keys: keys,
            };
            follow(
                &view.ui.engine.slices().sources,
                cx,
                |view: &mut SearchView, slice, cx| view.sync_sources(slice.as_ref(), cx),
            );
            follow(
                &view.ui.engine.slices().settings,
                cx,
                |view: &mut SearchView, slice, _| view.recent = recent::read(slice.as_ref()),
            );
            au_ui_kit::follow_when(
                &view.ui.engine.slices().library,
                cx,
                |before, after| before.revision != after.revision || before.tracks != after.tracks,
                |view: &mut SearchView, _, cx| view.refresh_likes(cx),
            );
            let sources = view.ui.engine.slices().sources.borrow().clone();
            view.sync_sources(sources.as_ref(), cx);
            if !view.text.trim().is_empty() {
                view.schedule_query(cx);
            }
            view
        })
    }

    /// Whatever is typed next replaces the text.
    fn focus_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }
}

/// Ctrl or Cmd, and nothing else. A browser on a Mac has both.
fn is_command(modifiers: &Modifiers) -> bool {
    modifiers.number_of_modifiers() == 1 && (modifiers.control || modifiers.platform)
}
