//! Editing stays with the selection. Only the text field holds a draft.
mod draw;
mod fields;
mod look;
mod place;

use au_contracts::engine::{Query, QueryResult};
use au_contracts::home::{EditOp, Tile};
use au_contracts::widget::{FieldKind, SettingField};
use au_ui_kit::{Registry, controls::field_state, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, Focusable as _, Keystroke, MouseButton, MouseDownEvent, Pixels, Point,
    Subscription, Task, Window,
};
use serde_json::{Value, json};

use crate::{
    editor::{info, layout},
    stage::Stage,
};
use draw::Pill;
use look::Look;

pub fn register(_: &mut Registry) {}

type BoxPx = Bounds<Pixels>;

#[derive(Clone)]
enum Action {
    Look,
    Open(String),
    Set(String, Option<Value>),
    Style(Look),
    Page(usize),
    Input,
    Back,
    Quiet,
}

enum Panel {
    Main,
    Look,
    Options(String),
}

struct Entry {
    state: Entity<InputState>,
    text: Option<(String, usize, String)>,
    _change: Subscription,
}

pub(crate) struct Cluster {
    ids: Vec<String>,
    panel: Panel,
    input: Option<Entry>,
    playlists: Vec<(Value, String)>,
    loading: bool,
    _query: Option<Task<()>>,
    visible: Vec<(BoxPx, Pill)>,
    /// What lies behind all of them.
    plate: Option<BoxPx>,
    focus: FocusHandle,
    index: usize,
    page: usize,
    return_to: (usize, usize),
}

impl Cluster {
    pub(crate) fn boxes(&self) -> impl Iterator<Item = BoxPx> + '_ {
        self.plate.into_iter()
    }

    fn hit(&self, p: Point<Pixels>) -> Option<usize> {
        self.visible.iter().position(|(b, _)| b.contains(&p))
    }

    fn focus_current(&self, window: &mut Window, cx: &mut Context<Stage>) {
        if let Some(input) = &self.input
            && self
                .visible
                .get(self.index)
                .is_some_and(|(_, p)| matches!(p.action, Action::Input))
        {
            input.state.focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }
}

impl Stage {
    fn selection(&self) -> Vec<Tile> {
        let Some(area) = &self.area else { return Vec::new() };
        let home = self.ui.engine.slices().home.borrow().clone();
        layout(&home.doc, area.kind)
            .tiles
            .iter()
            .filter(|tile| !tile.hidden && !tile.locked && self.editor.selected.contains(&tile.id))
            .cloned()
            .collect()
    }

    fn fields(&self, tiles: &[Tile]) -> Vec<SettingField> {
        if self.editor.selected.len() != 1 {
            return Vec::new();
        }
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        tiles
            .first()
            .and_then(|tile| info(&widgets, &tile.widget))
            .map(|i| i.settings.clone())
            .unwrap_or_default()
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        if !self.editor.loose || self.editor.dragging() {
            return;
        }
        let tiles = self.selection();
        if tiles.is_empty() {
            return;
        }
        let loading = self
            .fields(&tiles)
            .iter()
            .any(|f| matches!(f.kind, FieldKind::Playlist));
        let query = loading.then(|| {
            let answer = self.ui.engine.query(Query::Playlists);
            cx.spawn(async move |stage, cx| {
                let playlists = match answer.await {
                    Ok(QueryResult::Playlists(items)) => items.into_iter().map(|p| (json!(p.id), p.name)).collect(),
                    _ => Vec::new(),
                };
                let _ = stage.update(cx, |stage, cx| {
                    if let Some(s) = &mut stage.editor.settings {
                        s.playlists = playlists;
                        s.loading = false;
                        cx.notify();
                    }
                });
            })
        });
        self.editor.settings = Some(Cluster {
            ids: self.editor.selected.clone(),
            panel: Panel::Main,
            input: None,
            playlists: Vec::new(),
            loading,
            _query: query,
            visible: Vec::new(),
            plate: None,
            focus: cx.focus_handle(),
            index: 0,
            page: 0,
            return_to: (0, 0),
        });
        cx.notify();
    }

    pub(crate) fn turn_choice(&mut self, cx: &mut Context<Self>) {
        let tiles = self.selection();
        if let Some(tile) = tiles.first()
            && let Some(field) = self
                .fields(&tiles)
                .iter()
                .find(|f| matches!(f.kind, FieldKind::Choice { .. }))
            && let FieldKind::Choice { options } = &field.kind
            && let Some(value) = fields::next(fields::current(tile, field), options)
        {
            self.change(&Action::Set(field.key.clone(), Some(value)), cx);
        }
    }

    fn change(&mut self, action: &Action, cx: &mut Context<Self>) {
        let Some(kind) = self.area.as_ref().map(|a| a.kind) else {
            return;
        };
        for mut tile in self.selection() {
            match action {
                Action::Set(key, value) if self.editor.selected.len() == 1 => {
                    if !tile.config.is_object() {
                        tile.config = json!({});
                    }
                    if let Some(value) = value {
                        tile.config[key.as_str()] = value.clone();
                    } else if let Some(config) = tile.config.as_object_mut() {
                        config.remove(key);
                    }
                }
                Action::Style(look) => look.apply(&mut tile.style),
                _ => return,
            }
            self.edit(
                kind,
                EditOp::SetTile { layout: kind, tile },
                t!("tile_settings.changed"),
                cx,
            );
        }
    }

    fn open_field(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let tiles = self.selection();
        let Some(tile) = tiles.first() else { return };
        let Some(field) = self.fields(&tiles).into_iter().find(|f| f.key == key) else {
            return;
        };
        let Some(s) = &mut self.editor.settings else { return };
        s.panel = Panel::Options(key.clone());
        let (placeholder, value, text) = match field.kind {
            FieldKind::Text { max } => (
                field.label.clone().into(),
                fields::current(tile, &field).as_str().unwrap_or_default().to_owned(),
                Some((key, usize::from(max))),
            ),
            FieldKind::Icon => (t!("tile_settings.search"), String::new(), None),
            _ => return,
        };
        let max = text.as_ref().map(|(_, max)| *max);
        let text = text.map(|(key, limit)| (key, limit, value.clone()));
        let state = field_state(placeholder, window, cx);
        state.update(cx, |state, cx| {
            state.set_value(value, window, cx);
            state.focus(window, cx);
        });
        let change = cx.subscribe_in(&state, window, move |stage, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value();
                if let Some(limit) = max
                    && value.chars().count() > limit
                {
                    let short = value.chars().take(limit).collect::<String>();
                    state.update(cx, |state, cx| state.set_value(short, window, cx));
                }
                if let Some(s) = &mut stage.editor.settings {
                    s.page = 0;
                    s.index = 0;
                }
                cx.notify();
            }
        });
        s.input = Some(Entry {
            state,
            text,
            _change: change,
        });
    }

    pub(crate) fn finish_settings(&mut self, accept: bool, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut s) = self.editor.settings.take() else {
            return;
        };
        if accept
            && let Some(entry) = s.input.take()
            && let Some((key, max, original)) = entry.text
        {
            let value: String = entry.state.read(cx).value().chars().take(max).collect();
            if original != value {
                self.change(&Action::Set(key, Some(json!(value))), cx);
            }
        }
        if close || matches!(s.panel, Panel::Main) {
            if let Some(body) = s.ids.first().and_then(|id| self.tiles.get(id)) {
                body.read(cx).focus.clone().focus(window, cx);
            }
        } else {
            s.panel = Panel::Main;
            s.input = None;
            (s.page, s.index) = s.return_to;
            s.focus.focus(window, cx);
            self.editor.settings = Some(s);
        }
        cx.notify();
    }

    fn activate_setting(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.editor.settings else { return };
        let Some((_, pill)) = s.visible.get(index) else { return };
        let action = pill.action.clone();
        if matches!(action, Action::Quiet) {
            return;
        }
        s.index = index;
        s.focus_current(window, cx);
        if matches!(action, Action::Look | Action::Open(_)) {
            s.return_to = (s.page, index);
            s.index = 0;
            s.page = 0;
        }
        match action {
            Action::Look => s.panel = Panel::Look,
            Action::Open(key) => self.open_field(key, window, cx),
            Action::Page(page) => {
                s.page = page;
                s.index = 0;
            }
            Action::Back => self.finish_settings(true, false, window, cx),
            Action::Style(_) | Action::Set(..) => self.change(&action, cx),
            Action::Quiet | Action::Input => {}
        }
        cx.notify();
    }

    pub(crate) fn in_setting_input(&self, p: Point<Pixels>) -> bool {
        self.editor
            .settings
            .as_ref()
            .is_some_and(|s| s.hit(p).is_some_and(|i| matches!(s.visible[i].1.action, Action::Input)))
    }

    pub(crate) fn press_settings(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(index) = self.editor.settings.as_ref().and_then(|s| s.hit(e.position)) {
            if e.button == MouseButton::Left {
                self.activate_setting(index, window, cx);
            }
            return true;
        }
        if self
            .editor
            .settings
            .as_ref()
            .and_then(|s| s.plate)
            .is_some_and(|b| b.contains(&e.position))
        {
            return true;
        }
        self.finish_settings(true, true, window, cx);
        false
    }

    pub(crate) fn settings_key(
        &mut self,
        key: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let s = self.editor.settings.as_mut()?;
        let k = key.key.as_str();
        let typing = s
            .input
            .as_ref()
            .is_some_and(|i| i.state.focus_handle(cx).is_focused(window));
        match k {
            "escape" => self.finish_settings(false, false, window, cx),
            "enter" if typing && s.input.as_ref().is_some_and(|i| i.text.is_some()) => {
                self.finish_settings(true, false, window, cx);
            }
            "tab" | "up" | "down" | "left" | "right" if !typing || !matches!(k, "left" | "right") => {
                let backwards = matches!(k, "left" | "up") || k == "tab" && key.modifiers.shift;
                let n = s.visible.len();
                for _ in 0..n {
                    s.index = (s.index + if backwards { n - 1 } else { 1 }) % n;
                    if !matches!(s.visible[s.index].1.action, Action::Quiet) {
                        break;
                    }
                }
                s.focus_current(window, cx);
                cx.notify();
            }
            _ if typing => return Some(false),
            "enter" | "space" => {
                let index = s.index;
                self.activate_setting(index, window, cx);
            }
            _ => return None,
        }
        Some(true)
    }
}
