//! The command palette and shortcut editor share a single searchable list.

mod results;
mod view;

use au_contracts::engine::{Query, QueryResult};
use au_ui_kit::controls::field_state;
use au_ui_kit::{Registry, Tokens, UiCx, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, Keystroke, ParentElement as _, ScrollStrategy, SharedString,
    Styled as _, Subscription, Task, UniformListScrollHandle, Window, px,
};

use crate::keymap::{Bindings, HELP};
pub(crate) use results::Recent;
use results::{Action, Catalog, Filter, Row};

pub fn register(_: &mut Registry) {}

pub(crate) fn open(ui: &UiCx, recent: Recent, help: bool, window: &mut Window, cx: &mut App) {
    let placeholder = if help {
        t!("palette.filter")
    } else {
        t!("palette.placeholder")
    };
    let input = field_state(placeholder, window, cx);
    let focus = input.focus_handle(cx);
    let handle = window.window_handle();
    let palette = cx.new(|cx: &mut Context<Palette>| {
        let mut catalog = Catalog::new(ui, help, cx);
        let rows = catalog.local(Filter::new("", help), &recent);
        let selected = rows.iter().position(|row| row.item().is_some());
        let changes = cx.subscribe(&input, |view, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).value();
                view.find(value, cx);
            }
        });
        let weak = cx.weak_entity();
        let input_focus = focus.clone();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle || !input_focus.is_focused(window) {
                return;
            }
            let handled = weak.update(cx, |view, cx| view.key(&event.keystroke, window, cx));
            if matches!(handled, Ok(true)) {
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        Palette {
            ui: ui.clone(),
            input,
            catalog,
            recent,
            rows,
            selected,
            scroll: UniformListScrollHandle::new(),
            generation: 0,
            pending: None,
            failed: false,
            help,
            bindings: Bindings::load(ui),
            recording: None,
            conflict: None,
            _changes: changes,
            _keys: keys,
        }
    });

    // Root manages the modal focus stack, including restoration on backdrop dismissal.
    window.open_dialog(cx, move |dialog, _, cx| {
        let tokens = *Tokens::get(cx);
        dialog
            .centered()
            .w(px(560.0))
            .p_3()
            .close_button(false)
            .entrance(DialogEntrance::None)
            .bg(tokens.surface)
            .border_color(tokens.border)
            .child(palette.clone())
    });
    focus.focus(window, cx);
}

struct Palette {
    ui: UiCx,
    input: Entity<InputState>,
    catalog: Catalog,
    recent: Recent,
    rows: Vec<Row>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    generation: u64,
    pending: Option<Task<()>>,
    failed: bool,
    help: bool,
    bindings: Bindings,
    recording: Option<&'static str>,
    conflict: Option<SharedString>,
    _changes: Subscription,
    _keys: Subscription,
}

impl Palette {
    fn find(&mut self, value: SharedString, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
        self.failed = false;
        self.recording = None;
        self.conflict = None;
        let filter = Filter::new(&value, self.help);
        self.rows = self.catalog.local(filter, &self.recent);
        self.selected = self.rows.iter().position(|row| row.item().is_some());
        self.scroll.scroll_to_item_strict(0, ScrollStrategy::Top);
        if filter.search_library() {
            let generation = self.generation;
            let engine = self.ui.engine.clone();
            let text = filter.text.to_owned();
            self.pending = Some(cx.spawn(async move |view, cx| {
                let answer = engine.query(Query::Search { text, limit: 8 }).await;
                let _ = view.update(cx, |view, cx| {
                    if generation != view.generation {
                        return;
                    }
                    view.pending = None;
                    match answer {
                        Ok(QueryResult::Search(hits)) => {
                            Filter::new(&value, false).append(&mut view.rows, hits);
                            if view.selected.is_none() {
                                view.selected = view.rows.iter().position(|row| row.item().is_some());
                            }
                        }
                        _ => view.failed = true,
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    fn key(&mut self, stroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = stroke.key.as_str();
        let modifiers = stroke.modifiers;
        if key == "escape" && !modifiers.modified() {
            window.close_dialog(cx);
            return true;
        }
        if let Some(id) = self.recording {
            if !stroke.is_modifier_key() && !key.is_empty() {
                self.rebind(id, Some(stroke), cx);
            }
            return true;
        }
        let edge = modifiers.control && modifiers.number_of_modifiers() == 1 && matches!(key, "home" | "end");
        if !edge && modifiers.modified() {
            return false;
        }
        match key {
            "up" | "down" => self.move_by_one(key == "down", cx),
            "home" | "end" if edge => self.jump(key == "end", cx),
            "enter" => {
                if let Some(index) = self.selected {
                    self.choose(index, window, cx);
                }
            }
            _ => return false,
        }
        true
    }

    fn move_by_one(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(index) = self.selected else { return };
        let count = self.rows.len();
        let next = (1..=count)
            .map(|step| (index + if forward { step } else { count - step }) % count)
            .find(|&i| self.rows[i].item().is_some());
        self.select(next, cx);
    }

    fn jump(&mut self, last: bool, cx: &mut Context<Self>) {
        let mut choices = self.rows.iter().enumerate().filter(|(_, row)| row.item().is_some());
        let target = if last { choices.next_back() } else { choices.next() };
        self.select(target.map(|(index, _)| index), cx);
    }

    fn select(&mut self, target: Option<usize>, cx: &mut Context<Self>) {
        self.selected = target;
        if let Some(index) = target {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.rows.get(index).and_then(Row::item).cloned() else {
            return;
        };
        if self.help {
            if let Action::Command(id) = item.action {
                self.recording = Some(id);
                self.conflict = None;
                self.select(Some(index), cx);
                self.input.focus_handle(cx).focus(window, cx);
            }
            return;
        }
        window.close_dialog(cx);
        self.recent.remember(item.clone());
        match item.action {
            Action::Command(HELP) => open(&self.ui, self.recent.clone(), true, window, cx),
            action => action.run(&self.ui, cx),
        }
    }

    fn rebind(&mut self, id: &'static str, stroke: Option<&Keystroke>, cx: &mut Context<Self>) {
        self.conflict = self.bindings.edit(id, stroke, &self.ui, cx).err();
        self.recording = self.conflict.as_ref().map(|_| id);
        cx.notify();
    }
}
