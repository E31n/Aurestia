use au_contracts::home::Tile;
use au_contracts::widget::{FieldKind, SettingField};
use au_ui_kit::{IconName, Tokens, UiCx, t};
use gpui_kit::App;
use serde_json::{Value, json};

use super::{Action, Cluster, Panel, draw::Pill, look};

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

fn number(value: f64) -> Value {
    if value.fract() == 0. && value.abs() < i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn set(field: &SettingField, value: Value) -> Action {
    Action::Set(field.key.clone(), Some(value))
}

fn id(value: &Value) -> &Value {
    value.get("id").unwrap_or(value)
}

impl Cluster {
    pub(super) fn pills(&self, tiles: &[Tile], fields: &[SettingField], ui: &UiCx, cx: &App) -> Vec<Pill> {
        let Some(tile) = tiles.first() else { return Vec::new() };
        let t = Tokens::get(cx);
        let mut pills = Vec::new();
        match &self.panel {
            Panel::Main => {
                for field in fields {
                    self.setting(&mut pills, tile, field);
                }
                pills.push(Pill::new("look", t!("tile_settings.look"), Action::Look));
                return pills;
            }
            Panel::Look => look::options(&mut pills, tiles, t),
            Panel::Options(key) => {
                if let Some(field) = fields.iter().find(|f| &f.key == key) {
                    self.options(&mut pills, tile, field, ui, cx);
                }
            }
        }
        pills.push(Pill::new("back", t!("tile_settings.back"), Action::Back));
        pills
    }

    fn setting(&self, pills: &mut Vec<Pill>, tile: &Tile, field: &SettingField) {
        let value = current(tile, field);
        let key = &field.key;
        let open = || Action::Open(key.clone());
        let words = || value.as_str().unwrap_or_default().to_owned();
        let (value, action) = match &field.kind {
            FieldKind::Toggle => {
                let on = value.as_bool().unwrap_or(false);
                let label = if on {
                    t!("tile_settings.on")
                } else {
                    t!("tile_settings.off")
                };
                (label.to_string(), set(field, json!(!on)))
            }
            FieldKind::Choice { options } if options.len() <= 4 => {
                let action = next(value, options).map_or(Action::Quiet, |v| set(field, v));
                (words(), action)
            }
            FieldKind::Number { min, max, step } => {
                let n = value.as_f64().unwrap_or(*min).max(*min).min(*max);
                let button = |sign: f64| {
                    let target = (n + sign * *step).max(*min).min(*max);
                    if target == n {
                        Action::Quiet
                    } else {
                        set(field, number(target))
                    }
                };
                pills.push(
                    Pill::new(format!("{key}-minus"), t!("tile_settings.minus"), button(-1.))
                        .spoken(t!("tile_settings.decrease", name = field.label.as_str()))
                        .compact(),
                );
                pills.push(Pill::new(key.clone(), n.to_string(), Action::Quiet).label(&field.label));
                pills.push(
                    Pill::new(format!("{key}-plus"), t!("tile_settings.plus"), button(1.))
                        .spoken(t!("tile_settings.increase", name = field.label.as_str()))
                        .compact(),
                );
                return;
            }
            FieldKind::Choice { .. } | FieldKind::Text { .. } | FieldKind::Icon | FieldKind::Color => (words(), open()),
            FieldKind::Playlist | FieldKind::Source => {
                let name = value.get("name").and_then(Value::as_str).or_else(|| {
                    if !matches!(field.kind, FieldKind::Playlist) {
                        return None;
                    }
                    self.playlists
                        .iter()
                        .find(|(i, _)| i == id(value))
                        .map(|(_, n)| n.as_str())
                });
                (name.unwrap_or_default().to_owned(), open())
            }
            _ => (t!("tile_settings.widget").to_string(), Action::Quiet),
        };
        let display = if value.is_empty() {
            t!("tile_settings.choose").to_string()
        } else {
            value
        };
        pills.push(Pill::new(key.clone(), display, action).label(&field.label));
    }

    fn options(&self, pills: &mut Vec<Pill>, tile: &Tile, field: &SettingField, ui: &UiCx, cx: &App) {
        let value = current(tile, field);
        let option = |index: usize, label: &str, v: Value| {
            let checked = id(value) == id(&v);
            Pill::new(format!("option-{index}"), label.to_owned(), set(field, v)).checked(checked)
        };
        match &field.kind {
            FieldKind::Choice { options } => {
                for (index, name) in options.iter().enumerate() {
                    pills.push(option(index, name, json!(name)));
                }
            }
            FieldKind::Playlist => {
                if self.loading {
                    pills.push(Pill::new("loading", t!("tile_settings.loading"), Action::Quiet));
                }
                for (index, (id, name)) in self.playlists.iter().enumerate() {
                    pills.push(option(index, name, id.clone()));
                }
            }
            FieldKind::Source => {
                for (index, source) in ui.engine.slices().sources.borrow().sources.iter().enumerate() {
                    let c = &source.config;
                    pills.push(option(index, &c.name, json!({"id": c.id, "name": c.name})));
                }
            }
            FieldKind::Color => {
                look::colours(pills, Tokens::get(cx), |colour| {
                    let selected = if let Some(colour) = colour {
                        tile.config.get(&field.key).and_then(Value::as_str) == Some(colour)
                    } else {
                        tile.config.get(&field.key).is_none()
                    };
                    (Action::Set(field.key.clone(), colour.map(|c| json!(c))), selected)
                });
            }
            FieldKind::Text { .. } => {
                pills.push(Pill::new("input", field.label.clone(), Action::Input));
            }
            FieldKind::Icon => {
                pills.push(Pill::new("input", t!("tile_settings.search"), Action::Input));
                let search = self
                    .input
                    .as_ref()
                    .map(|i| i.state.read(cx).value().to_lowercase())
                    .unwrap_or_default();
                for icon in IconName::all().iter().filter(|i| i.name().contains(&search)).take(24) {
                    let name = icon.name();
                    pills.push(
                        Pill::new(format!("icon-{name}"), name, set(field, json!(name)))
                            .icon(*icon)
                            .checked(value.as_str() == Some(name)),
                    );
                }
            }
            _ => {}
        }
        if pills.is_empty() || matches!(field.kind, FieldKind::Icon) && pills.len() == 1 {
            pills.push(Pill::new("empty", t!("tile_settings.empty"), Action::Quiet));
        }
    }
}
