use au_contracts::home::Tile;
use au_contracts::widget::{FieldKind, SettingField};
use au_ui_kit::controls::{Entry, SliderEvent, SliderState, dropdown_state, field_state, on_choose};
use au_ui_kit::visualizer::{Kind, Part};
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::InputEvent;
use gpui_kit::{App, AppContext as _, Context, Focusable as _, Hsla, SharedString, Window};
use serde_json::{Value, json};

use super::{Action, Cluster, Menu, Range, Stage, TextEntry, look};

pub(super) struct Row {
    pub id: String,
    pub label: SharedString,
    pub control: Control,
}

pub(super) struct Item {
    pub label: SharedString,
    pub action: Action,
    pub selected: bool,
    pub colour: Option<Hsla>,
}

impl Item {
    pub(super) fn new(label: SharedString, action: Action, selected: bool) -> Self {
        Self {
            label,
            action,
            selected,
            colour: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Number {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub value: f64,
    pub percent: bool,
    pub opacity: bool,
}

impl Number {
    pub(super) fn rounded(self, value: f32) -> f64 {
        if value >= self.max as f32 {
            return self.max;
        }
        let ticks = ((f64::from(value) - self.min) / self.step).round();
        let value = (self.min + ticks * self.step).min(self.max).max(self.min);
        (value * 1e9).round() / 1e9
    }

    fn action(self, id: String, value: f64) -> Action {
        if self.opacity {
            return Action::Style(look::Look::Opacity((value < 100.).then_some(value as f32 / 100.)));
        }
        let value = if value.fract() == 0. && value.abs() < i64::MAX as f64 {
            json!(value as i64)
        } else {
            json!(value)
        };
        Action::Set(id, Some(value))
    }
}

pub(super) enum Control {
    Head,
    Heading,
    Warning,
    Note(SharedString),
    Toggle(bool),
    Number(Number),
    Text { value: String, max: usize },
    Colours(Vec<Item>),
    Segments(Vec<Item>),
    Menu(Vec<Item>),
    Icon(String),
    Reset(bool),
}

impl Control {
    pub(super) fn enabled(&self) -> bool {
        !matches!(self, Self::Heading | Self::Warning | Self::Note(_) | Self::Reset(false))
    }
}

impl Row {
    pub(super) fn new(id: &str, label: SharedString, control: Control) -> Self {
        Self {
            id: id.to_owned(),
            label,
            control,
        }
    }
}

pub(super) fn shown(widget_id: &str, config: &Value, key: &str) -> bool {
    if widget_id != "visualizer" {
        return true;
    }
    let part = match key {
        "bars" => Part::Bars,
        "thickness" => Part::Thickness,
        "length" => Part::Length,
        "rounding" => Part::Rounding,
        "segments" => Part::Segments,
        "tips" => Part::Tips,
        "tipSize" if config.get("tips").and_then(Value::as_bool) == Some(true) => Part::Tips,
        "tipSize" => return false,
        "echo" => Part::Echo,
        "hole" => Part::Hole,
        "flip" => Part::Flip,
        "centred" => Part::Centred,
        "fade" => Part::Fade,
        _ => return true,
    };
    config
        .get("style")
        .and_then(Value::as_str)
        .and_then(Kind::named)
        .unwrap_or(Kind::Bars)
        .parts()
        .contains(&part)
}

pub(super) fn current<'a>(tile: &'a Tile, field: &'a SettingField) -> &'a Value {
    tile.config.get(&field.key).unwrap_or(&field.default)
}

pub(super) fn next(current: &Value, options: &[String]) -> Option<Value> {
    let index = options
        .iter()
        .position(|v| current.as_str() == Some(v.as_str()))
        .map_or(0, |i| i + 1);
    options
        .get(index)
        .or_else(|| options.first())
        .cloned()
        .map(Value::String)
}

pub(super) fn title(name: &str) -> SharedString {
    let words = name.replace('-', " ");
    let mut letters = words.chars();
    let Some(first) = letters.next() else {
        return words.into();
    };
    format!("{}{}", first.to_uppercase(), letters.as_str()).into()
}

fn id(value: &Value) -> &Value {
    value.get("id").unwrap_or(value)
}

impl Cluster {
    pub(super) fn build_rows(&self, tiles: &[Tile], fields: &[SettingField], ui: &UiCx, cx: &App) -> Vec<Row> {
        let Some(first) = tiles.first() else { return Vec::new() };
        let widgets = ui.engine.slices().widgets.borrow().clone();
        let name = if tiles.len() == 1 {
            super::info(&widgets, &first.widget)
                .map_or_else(|| title(&first.widget), |widget| widget.name.clone().into())
        } else {
            t!("tile_settings.tiles", count = tiles.len().to_string())
        };
        let mut rows = vec![Row::new("card-head", name, Control::Head)];
        for field in fields {
            rows.push(self.setting(tiles, field, ui, cx));
        }
        let home = ui.engine.slices().home.borrow().clone();
        look::rows(&mut rows, tiles, Tokens::get(cx), &home, &self.families, &widgets);
        if tiles.iter().any(|t| t.rect.w < 11. || t.rect.h < 11.) {
            rows.push(Row::new("warning", t!("tile_settings.warning"), Control::Warning));
        }
        if tiles.len() == 1 {
            let widget = super::info(&widgets, &first.widget);
            let changed = first.style != Default::default()
                || first.config.as_object().is_some_and(|config| {
                    config.iter().any(|(key, value)| {
                        !widget.is_some_and(|w| w.settings.iter().any(|f| f.key == *key && f.default == *value))
                    })
                });
            rows.push(Row::new("reset", t!("tile_settings.reset"), Control::Reset(changed)));
        }
        rows
    }

    fn setting(&self, tiles: &[Tile], field: &SettingField, ui: &UiCx, cx: &App) -> Row {
        let key = &field.key;
        let value = current(&tiles[0], field);
        let same = tiles.iter().all(|t| current(t, field) == value);
        let words = || value.as_str().unwrap_or_default().to_owned();
        let mut label = field.label.as_str();
        let option = |name: SharedString, v: Value| {
            let selected = same && id(value) == id(&v);
            Item::new(name, Action::Set(key.clone(), Some(v)), selected)
        };
        let control = match &field.kind {
            FieldKind::Toggle => Control::Toggle(same && value.as_bool().unwrap_or(false)),
            FieldKind::Choice { options } => {
                let items = options
                    .iter()
                    .map(|name| {
                        // The original "dots" and "ascii" names are stable IDs in saved layouts.
                        let label = match (tiles[0].widget.as_str(), key.as_str(), name.as_str()) {
                            ("visualizer", "style", "dots") => "Floating dots".into(),
                            ("visualizer", "style", "matrix") => "Dots".into(),
                            ("visualizer", "style", "ascii") => "ASCII bars".into(),
                            ("visualizer", "style", "ascii-line") => "ASCII line".into(),
                            ("visualizer", "style", "led") => "LED".into(),
                            _ => title(name),
                        };
                        option(label, json!(name))
                    })
                    .collect();
                if options.len() <= 3 && options.iter().map(|s| s.chars().count()).sum::<usize>() <= 20 {
                    Control::Segments(items)
                } else {
                    Control::Menu(items)
                }
            }
            FieldKind::Number { min, max, step } => {
                let percent = label.ends_with(" %");
                if let Some(short) = label.strip_suffix(" %") {
                    label = short;
                }
                Control::Number(Number {
                    min: *min,
                    max: *max,
                    step: if *step > 0. { *step } else { 1. },
                    value: value.as_f64().unwrap_or(*min).max(*min).min(*max),
                    percent,
                    opacity: false,
                })
            }
            FieldKind::Text { max } => Control::Text {
                value: if same { words() } else { String::new() },
                max: usize::from(*max),
            },
            FieldKind::Icon => Control::Icon(if same { words() } else { String::new() }),
            FieldKind::Playlist if self.loading => Control::Note(t!("tile_settings.loading")),
            FieldKind::Playlist => Control::Menu(
                self.playlists
                    .iter()
                    .map(|(v, name)| option(name.clone().into(), v.clone()))
                    .collect(),
            ),
            FieldKind::Source => Control::Menu(
                ui.engine
                    .slices()
                    .sources
                    .borrow()
                    .sources
                    .iter()
                    .map(|source| {
                        let c = &source.config;
                        option(c.name.clone().into(), json!({"id": c.id, "name": c.name}))
                    })
                    .collect(),
            ),
            FieldKind::Color => look::colours(Tokens::get(cx), |name| {
                let selected = tiles
                    .iter()
                    .all(|tile| tile.config.get(key).and_then(Value::as_str) == name);
                (Action::Set(key.clone(), name.map(|s| json!(s))), selected)
            }),
            _ => Control::Note(t!("tile_settings.widget")),
        };
        let control = match control {
            Control::Menu(items) | Control::Segments(items) if items.is_empty() => {
                Control::Note(t!("tile_settings.empty"))
            }
            other => other,
        };
        Row::new(key, label.to_owned().into(), control)
    }

    pub(super) fn prepare(&mut self, window: &mut Window, cx: &mut Context<Stage>) {
        for row in &self.rows {
            self.focus.entry(row.id.clone()).or_insert_with(|| cx.focus_handle());
            let id = &row.id;
            match &row.control {
                Control::Text { value, max } => {
                    let entry = self
                        .inputs
                        .entry(id.clone())
                        .or_insert_with(|| TextEntry::new(id, *max, window, cx));
                    if entry.saved != *value && !entry.state.focus_handle(cx).is_focused(window) {
                        entry.saved.clone_from(value);
                        entry
                            .state
                            .update(cx, |state, cx| state.set_value(value.clone(), window, cx));
                    }
                }
                Control::Number(number) => {
                    let range = self
                        .sliders
                        .entry(id.clone())
                        .or_insert_with(|| Range::new(id, *number, cx));
                    let value = number.value as f32;
                    if self.dragging.as_ref() != Some(id) && range.state.read(cx).value().end() != value {
                        range.state.update(cx, |state, cx| state.set_value(value, window, cx));
                    }
                }
                Control::Menu(items) => {
                    let entries = items
                        .iter()
                        .enumerate()
                        .map(|(i, item)| Entry::new(i.to_string(), item.label.clone()))
                        .collect::<Vec<_>>();
                    let chosen = items
                        .iter()
                        .position(|i| i.selected)
                        .map(|i| i.to_string())
                        .unwrap_or_default();
                    let menu = self
                        .menus
                        .entry(id.clone())
                        .or_insert_with(|| Menu::new(id, entries.clone(), &chosen, window, cx));
                    if menu.entries != entries {
                        menu.entries.clone_from(&entries);
                        menu.state.update(cx, |s, cx| s.set_items(entries.into(), window, cx));
                    }
                    menu.sync(&chosen, window, cx);
                }
                Control::Icon(chosen) => {
                    let menu = self.menus.entry(id.clone()).or_insert_with(|| {
                        let icons = IconName::all()
                            .iter()
                            .map(|icon| Entry::new(icon.name(), title(icon.name())))
                            .collect();
                        Menu::new(id, icons, chosen, window, cx)
                    });
                    menu.sync(chosen, window, cx);
                }
                _ => {}
            }
        }
    }
}

impl Menu {
    fn new(id: &str, entries: Vec<Entry>, chosen: &str, window: &mut Window, cx: &mut Context<Stage>) -> Self {
        let state = dropdown_state(entries.clone(), chosen, window, cx);
        let id = id.to_owned();
        let change = on_choose(&state, cx, move |stage, value, cx| {
            let Some(row) = stage
                .editor
                .settings
                .as_ref()
                .and_then(|s| s.rows.iter().find(|r| r.id == id))
            else {
                return;
            };
            let action = match &row.control {
                Control::Icon(_) => Some(Action::Set(id.clone(), Some(json!(value.as_ref())))),
                Control::Menu(items) => value
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| items.get(i))
                    .map(|item| item.action.clone()),
                _ => None,
            };
            if let Some(action) = action {
                stage.change(action, cx);
            }
        });
        Self {
            state,
            entries,
            _change: change,
        }
    }

    fn sync(&self, chosen: &str, window: &mut Window, cx: &mut Context<Stage>) {
        let current = self.state.read(cx).selected_value();
        if current.map_or("", |v| v.as_ref()) == chosen {
            return;
        }
        let index = self
            .entries
            .iter()
            .position(|e| e.value == chosen)
            .map(|i| IndexPath::default().row(i));
        if index.is_some() || current.is_some() {
            self.state.update(cx, |s, cx| s.set_selected_index(index, window, cx));
        }
    }
}

impl TextEntry {
    fn new(id: &str, max: usize, window: &mut Window, cx: &mut Context<Stage>) -> Self {
        let state = field_state("", window, cx);
        let id = id.to_owned();
        let change = cx.subscribe_in(
            &state,
            window,
            move |stage, input, event: &InputEvent, window, cx| match event {
                InputEvent::Blur | InputEvent::PressEnter { .. } => stage.save_text(&id, cx),
                InputEvent::Change => {
                    let value = input.read(cx).value();
                    if value.chars().count() > max {
                        let short = value.chars().take(max).collect::<String>();
                        input.update(cx, |state, cx| state.set_value(short, window, cx));
                    }
                }
                _ => {}
            },
        );
        Self {
            state,
            saved: String::new(),
            max,
            _change: change,
        }
    }
}

impl Range {
    fn new(id: &str, number: Number, cx: &mut Context<Stage>) -> Self {
        let state = cx.new(|_| {
            SliderState::new()
                .min(number.min as f32)
                .max(number.max as f32)
                .step(number.step as f32)
                .default_value(number.value as f32)
        });
        let id = id.to_owned();
        let change = cx.subscribe(&state, move |stage, _, event: &SliderEvent, cx| {
            let Some(s) = &mut stage.editor.settings else { return };
            let (value, done) = match event {
                SliderEvent::Change(v) => (v.end(), false),
                SliderEvent::Release(v) => (v.end(), true),
            };
            let Some(Control::Number(n)) = s.rows.iter().find(|r| r.id == id).map(|r| &r.control) else {
                return;
            };
            let n = *n;
            let value = n.rounded(value);
            let changed = n.rounded(n.value as f32) != value;
            if done {
                s.dragging = None;
                let had_draft = s.draft.take().is_some();
                s.preview_dirty = !changed && (had_draft || s.preview_dirty);
                if changed {
                    stage.change(n.action(id.clone(), value), cx);
                }
            } else {
                if s.dragging.as_ref() == Some(&id) && s.draft.as_ref().is_some_and(|(v, _)| *v == value) {
                    return;
                }
                s.dragging = Some(id.clone());
                s.draft = changed.then(|| (value, n.action(id.clone(), value)));
                s.preview_dirty = true;
            }
            cx.notify();
        });
        Self { state, _change: change }
    }
}
