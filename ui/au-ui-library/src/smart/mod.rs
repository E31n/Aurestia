//! Build a smart playlist on a visit to Playlists, including when opened from the palette.

mod choices;
mod preview;
mod render;
mod rules;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use au_contracts::engine::{Intent, PlaylistIntent, Query, QueryResult};
use au_contracts::model::Playlist;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::field_state;
use au_ui_kit::{Command, Registry, UiCx, follow, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, ScrollHandle, SharedString,
    Subscription, Task, Window,
};

use self::preview::{Coverage, Preview};
use self::rules::{Draft, Template};

pub(crate) const PAGE: &str = "smart";

pub fn register(reg: &mut Registry) {
    reg.command(Command {
        id: "library.new-smart-playlist",
        title: "smart.new",
        section: "smart.section",
        keys: &[],
        widgets: None,
        run: |ui, cx| show(ui, None, cx),
    });
}

// Keep data, not the view. A view owns its Nav and keeping it in Nav would make a cycle.
#[derive(Default)]
struct Visit {
    original: Option<Playlist>,
    draft: Option<Draft>,
    scroll: ScrollHandle,
}

type Memory = Rc<RefCell<Visit>>;

pub(crate) fn show(ui: &UiCx, playlist: Option<Playlist>, cx: &mut App) {
    let route = Route {
        kind: RouteKind::Playlists,
        id: playlist.as_ref().map(|p| p.id.0),
        text: Some(PAGE.into()),
    };
    if route != ui.nav.current(cx) {
        ui.nav.go(route, cx);
        ui.nav.keep::<Memory>("smart", cx).borrow_mut().original = playlist;
    }
}

pub(crate) fn open(ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let original = ui.nav.keep::<Memory>("smart", cx).borrow().original.clone();
    smart_editor(original, ui, window, cx)
}

/// Create a playlist, or start from an existing playlist's name, rules, order and limit.
pub fn smart_editor(playlist: Option<Playlist>, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let memory = ui.nav.keep::<Memory>("smart", cx);
    let initial = Draft::new(playlist.as_ref());
    let draft = memory.borrow().draft.clone().unwrap_or_else(|| initial.clone());
    memory.borrow_mut().original = playlist;
    cx.new(|cx| {
        let focus = cx.focus_handle();
        let root = focus.clone();
        let menu_open = Rc::new(Cell::new(false));
        let menu = menu_open.clone();
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle
                && event.keystroke.key == "escape"
                && !event.keystroke.modifiers.modified()
                && !menu.get()
                && root.contains_focused(window, cx)
            {
                window.prevent_default();
                cx.stop_propagation();
                let _ = weak.update(cx, |editor: &mut Editor, cx| editor.cancel(window, cx));
            }
        });
        let revision = ui.engine.slices().library.borrow().revision;
        let mut editor = Editor {
            ui,
            initial,
            draft,
            memory,
            revision,
            focus,
            menu_open,
            inputs: BTreeMap::new(),
            playlists: Vec::new(),
            preview: Preview::default(),
            coverage: Coverage::default(),
            _keys: keys,
            _lists: None,
        };
        let name = editor.input(Part::Name, t!("smart.new"), window, cx);
        window.focus(&name.focus_handle(cx), cx);
        let slices = editor.ui.engine.slices();
        follow(&slices.sources, cx, |_: &mut Editor, _, cx| cx.notify());
        follow(&slices.library, cx, |editor: &mut Editor, library, cx| {
            if editor.revision != library.revision {
                editor.revision = library.revision;
                editor.reload(cx);
            }
        });
        editor.reload(cx);
        editor
    })
    .into()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Name,
    Limit,
    Value(usize, bool),
}

impl Part {
    fn text(self, draft: &mut Draft) -> Option<&mut String> {
        match self {
            Self::Name => Some(&mut draft.name),
            Self::Limit => draft.limit.as_mut(),
            Self::Value(index, upper) => {
                let row = draft.rows.get_mut(index)?;
                Some(if upper { &mut row.second } else { &mut row.first })
            }
        }
    }
}

struct Binding {
    input: Entity<InputState>,
    hint: SharedString,
    _events: Subscription,
}

struct Editor {
    ui: UiCx,
    initial: Draft,
    draft: Draft,
    memory: Memory,
    revision: u64,
    focus: FocusHandle,
    menu_open: Rc<Cell<bool>>,
    inputs: BTreeMap<Part, Binding>,
    playlists: Vec<(String, SharedString)>,
    preview: Preview,
    coverage: Coverage,
    _keys: Subscription,
    _lists: Option<Task<()>>,
}

impl Editor {
    fn reload(&mut self, cx: &mut Context<Self>) {
        let engine = self.ui.engine.clone();
        self._lists = Some(cx.spawn(async move |view, cx| {
            if let Ok(QueryResult::Playlists(lists)) = engine.query(Query::Playlists).await {
                let _ = view.update(cx, |view, cx| {
                    let id = view.memory.borrow().original.as_ref().map(|p| p.id);
                    view.playlists = lists
                        .into_iter()
                        .filter(|p| Some(p.id) != id)
                        .map(|p| (p.id.0.to_string(), p.name.into()))
                        .collect();
                    cx.notify();
                });
            }
        }));
        self.coverage = Coverage::default();
        self.refresh(false, cx);
    }

    fn input(
        &mut self,
        part: Part,
        hint: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(binding) = self.inputs.get(&part)
            && binding.hint == hint
        {
            return binding.input.clone();
        }
        let input = field_state(hint.clone(), window, cx);
        if let Some(value) = part.text(&mut self.draft).filter(|s| !s.is_empty()) {
            input.update(cx, |state, cx| state.set_value(value.clone(), window, cx));
        }
        let events = cx.subscribe(&input, move |view: &mut Self, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(text) = part.text(&mut view.draft)
            {
                let value = input.read(cx).value().to_string();
                if *text != value {
                    *text = value;
                    view.changed(cx);
                }
            }
        });
        self.inputs.insert(
            part,
            Binding {
                input: input.clone(),
                hint,
                _events: events,
            },
        );
        input
    }

    fn apply(&mut self, template: Template, label: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.apply(template);
        if self.draft.name.trim().is_empty() {
            self.draft.name = label.to_string();
            if let Some(name) = self.inputs.get(&Part::Name) {
                name.input.update(cx, |state, cx| state.set_value(label, window, cx));
            }
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // Preserve cursor and undo history for unchanged inputs, even across a preview response.
        self.inputs.retain(|part, binding| {
            part.text(&mut self.draft)
                .is_some_and(|text| binding.input.read(cx).value().as_ref() == text.as_str())
        });
        self.memory.borrow_mut().draft = Some(self.draft.clone());
        self.refresh(true, cx);
        cx.notify();
    }

    fn save(&self, cx: &mut App) {
        let name = self.draft.name.trim();
        if !name.is_empty()
            && let Some(rules) = self.draft.rules()
        {
            let id = self.memory.borrow().original.as_ref().map(|p| p.id);
            self.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::SaveSmart {
                id,
                name: name.into(),
                rules,
            }));
            leave(&self.ui, cx);
        }
    }

    fn cancel(&self, window: &mut Window, cx: &mut App) {
        if self.draft == self.initial {
            leave(&self.ui, cx);
            return;
        }
        let ui = self.ui.clone();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let ui = ui.clone();
            alert
                .title(t!("smart.discard-title"))
                .description(t!("smart.discard-help"))
                .confirm()
                .ok_text(t!("smart.discard"))
                .cancel_text(t!("smart.keep"))
                .on_ok(move |_, _, cx| {
                    leave(&ui, cx);
                    true
                })
        });
    }
}

fn leave(ui: &UiCx, cx: &mut App) {
    if ui.nav.can_go_back(cx) {
        ui.nav.back(cx);
    } else {
        ui.nav.go(
            Route {
                kind: RouteKind::Playlists,
                id: None,
                text: None,
            },
            cx,
        );
    }
}
