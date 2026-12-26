//! One card per selection. Input and slider entities live as long as the card.
mod draw;
mod fields;
mod look;

use std::collections::HashMap;

use au_contracts::engine::{Query, QueryResult};
use au_contracts::home::{ArtRef, EditOp, FontRef, Tile};
use au_contracts::widget::{FieldKind, SettingField};
use au_ui_kit::controls::{DropdownState, SliderState};
use au_ui_kit::{Registry, t};
use gpui_kit::component::input::InputState;
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, Focusable as _, Keystroke, MouseDownEvent, Pixels, Point, ScrollHandle,
    Subscription, Task, Window,
};
use serde_json::{Value, json};

use crate::{
    editor::{info, layout},
    stage::Stage,
};
use fields::{Control, Row};
use look::Look;

pub fn register(_: &mut Registry) {}

type BoxPx = Bounds<Pixels>;

#[derive(Clone)]
enum Action {
    Set(String, Option<Value>),
    Style(Look),
    Font(Option<FontRef>),
    Picture(Option<ArtRef>),
    RetryPicture,
    #[cfg(not(target_family = "wasm"))]
    EmblemPicture(ArtRef),
    #[cfg(not(target_family = "wasm"))]
    PickPicture {
        emblem: bool,
    },
    Reset,
}

impl Action {
    fn apply(&self, tile: &mut Tile) {
        match self {
            Action::Set(key, value) => {
                if !tile.config.is_object() {
                    tile.config = json!({});
                }
                if let Some(value) = value {
                    tile.config[key.as_str()] = value.clone();
                } else if let Some(config) = tile.config.as_object_mut() {
                    config.remove(key);
                }
            }
            Action::RetryPicture => {}
            Action::Style(look) => look.apply(&mut tile.style),
            Action::Font(font) => tile.style.font.clone_from(font),
            #[cfg(not(target_family = "wasm"))]
            Action::PickPicture { .. } => {}
            #[cfg(not(target_family = "wasm"))]
            Action::EmblemPicture(art) => {
                tile.style.picture = Some(art.clone());
                Action::Set(crate::tile::EMBLEM.into(), Some(json!(crate::tile::PICTURE))).apply(tile);
            }
            Action::Picture(picture) => {
                tile.style.picture.clone_from(picture);
                if picture.is_none() && crate::tile::emblem(tile) == Some(crate::tile::PICTURE) {
                    Action::Set(crate::tile::EMBLEM.into(), None).apply(tile);
                }
            }
            Action::Reset => {
                tile.style = Default::default();
                tile.config = json!({});
            }
        }
    }
}

struct TextEntry {
    state: Entity<InputState>,
    saved: String,
    max: usize,
    _change: Subscription,
}

struct Menu {
    state: Entity<DropdownState>,
    entries: Vec<au_ui_kit::controls::Entry>,
    _change: Subscription,
}

struct Range {
    state: Entity<SliderState>,
    _change: Subscription,
}

pub(crate) struct Cluster {
    ids: Vec<String>,
    playlists: Vec<(Value, String)>,
    families: Vec<String>,
    loading: bool,
    _query: Option<Task<()>>,
    #[cfg(not(target_family = "wasm"))]
    _picker: Option<Task<()>>,
    picture_error: Option<&'static str>,
    card: Option<BoxPx>,
    scroll: ScrollHandle,
    rows: Vec<Row>,
    hidden_rows: usize,
    pub(crate) row_tokens: Option<au_ui_kit::Tokens>,
    focus: HashMap<String, FocusHandle>,
    inputs: HashMap<String, TextEntry>,
    menus: HashMap<String, Menu>,
    sliders: HashMap<String, Range>,
    dragging: Option<String>,
    draft: Option<(f64, Action)>,
    pub(crate) preview_dirty: bool,
}

impl Cluster {
    pub(crate) fn preview(&self, tile: &mut Tile) {
        if let Some((_, action)) = &self.draft
            && !tile.locked
            && self.ids.contains(&tile.id)
        {
            action.apply(tile);
        }
    }

    pub(crate) fn boxes(&self) -> impl Iterator<Item = BoxPx> + '_ {
        self.card.into_iter()
    }

    fn focused(&self, window: &Window, cx: &Context<Stage>) -> Option<usize> {
        self.rows.iter().position(|row| {
            self.focus
                .get(&row.id)
                .is_some_and(|focus| focus.contains_focused(window, cx))
        })
    }

    fn tab(&self, backwards: bool, window: &mut Window, cx: &mut Context<Stage>) {
        let n = self.rows.len();
        let mut index = self.focused(window, cx).unwrap_or_default();
        for _ in 0..n {
            index = (index + if backwards { n - 1 } else { 1 }) % n;
            let row = &self.rows[index];
            if !row.control.enabled() {
                continue;
            }
            let Some(focus) = self.focus.get(&row.id) else { continue };
            self.scroll.scroll_to_item(index);
            focus.focus(window, cx);
            match &row.control {
                Control::Text { .. } => {
                    if let Some(input) = self.inputs.get(&row.id) {
                        input.state.focus_handle(cx).focus(window, cx);
                    }
                }
                Control::Menu(_) | Control::Icon(_) => {
                    if let Some(menu) = self.menus.get(&row.id) {
                        menu.state.focus_handle(cx).focus(window, cx);
                    }
                }
                Control::Segments(..) | Control::Colours(..) => {}
                _ => window.focus_next(cx),
            }
            cx.notify();
            break;
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn vector_file(path: &std::path::Path) -> Option<au_contracts::home::Emblem> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut source = String::new();
    file.take(au_home::emblem::MAX_BYTES as u64 + 1)
        .read_to_string(&mut source)
        .ok()?;
    au_home::emblem::from_svg(&source)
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
        let Some(first) = tiles.first() else { return Vec::new() };
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        let Some(widget) = info(&widgets, &first.widget) else {
            return Vec::new();
        };
        let mut common = widget.settings.clone();
        for tile in tiles {
            let Some(widget) = info(&widgets, &tile.widget) else {
                return Vec::new();
            };
            let mut config = json!({});
            if tile.widget == "visualizer" {
                for field in &widget.settings {
                    if matches!(field.key.as_str(), "style" | "tips") {
                        config[field.key.as_str()] = fields::current(tile, field).clone();
                    }
                }
            }
            common.retain(|f| widget.settings.contains(f) && fields::shown(&tile.widget, &config, &f.key));
        }
        common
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
                        s.row_tokens = None;
                        cx.notify();
                    }
                });
            })
        });
        let mut families = cx.text_system().all_font_names();
        families.retain(|name| !name.is_empty() && !name.starts_with('@') && name != au_ui_kit::font_family());
        families.sort_unstable();
        families.dedup();
        self.editor.settings = Some(Cluster {
            families,
            ids: self.editor.selected.clone(),
            playlists: Vec::new(),
            loading,
            _query: query,
            #[cfg(not(target_family = "wasm"))]
            _picker: None,
            picture_error: None,
            card: None,
            scroll: ScrollHandle::new(),
            rows: Vec::new(),
            hidden_rows: 0,
            row_tokens: None,
            focus: HashMap::new(),
            inputs: HashMap::new(),
            menus: HashMap::new(),
            sliders: HashMap::new(),
            dragging: None,
            draft: None,
            preview_dirty: false,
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
            self.change(Action::Set(field.key.clone(), Some(value)), cx);
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn pick_tile_picture(&mut self, emblem: bool, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.editor.settings else {
            return;
        };
        // Restore the actual choice even if the native picker is cancelled.
        settings.row_tokens = None;
        settings.picture_error = None;
        cx.notify();
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(if emblem {
                t!("tile_settings.choose-emblem")
            } else {
                t!("tile_settings.choose-picture")
            }),
        });
        let executor = cx.background_executor().clone();
        // Closing or replacing the selection drops this task too.
        settings._picker = Some(cx.spawn(async move |stage, cx| {
            let Ok(Ok(Some(paths))) = picker.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
            let allowed = ["png", "apng", "gif", "webp", "jpg", "jpeg"]
                .iter()
                .any(|format| ext.eq_ignore_ascii_case(format));
            let vector = if emblem && ext.eq_ignore_ascii_case("svg") {
                let source = path.clone();
                executor.spawn(async move { vector_file(&source) }).await
            } else {
                None
            };
            let _ = stage.update(cx, |stage, cx| {
                if let Some(sign) = vector
                    && stage.accepts_sign(&sign)
                {
                    stage.change(Action::Set(crate::tile::EMBLEM.into(), Some(json!(sign))), cx);
                } else if allowed && let Some(path) = path.to_str() {
                    let art = ArtRef::File { path: path.to_owned() };
                    let action = if emblem {
                        Action::EmblemPicture(art)
                    } else {
                        Action::Picture(Some(art))
                    };
                    stage.change(action, cx);
                } else if let Some(s) = &mut stage.editor.settings {
                    s.picture_error = Some(if emblem { "look-emblem" } else { "look-picture" });
                    cx.notify();
                }
            });
        }));
    }

    fn change(&mut self, action: Action, cx: &mut Context<Self>) {
        let Some(kind) = self.area.as_ref().map(|a| a.kind) else {
            return;
        };
        if matches!(action, Action::RetryPicture) {
            if let Some(s) = &mut self.editor.settings {
                s.row_tokens = None;
                s.picture_error = None;
            }
            self.ui.engine.dispatch(au_contracts::engine::Intent::Home(
                au_contracts::engine::HomeIntent::RetryArt,
            ));
            cx.notify();
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Action::PickPicture { emblem } = &action {
            self.pick_tile_picture(*emblem, cx);
            return;
        }
        if let Some(s) = &mut self.editor.settings {
            s.picture_error = None;
        }
        for mut tile in self.selection() {
            action.apply(&mut tile);
            self.edit(
                kind,
                EditOp::SetTile { layout: kind, tile },
                t!("tile_settings.changed"),
                cx,
            );
        }
    }

    fn save_text(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.editor.settings.as_mut().and_then(|s| s.inputs.get_mut(id)) else {
            return;
        };
        let value: String = entry.state.read(cx).value().chars().take(entry.max).collect();
        if value != entry.saved {
            entry.saved.clone_from(&value);
            self.change(Action::Set(id.to_owned(), Some(json!(value))), cx);
        }
    }

    pub(crate) fn finish_settings(&mut self, accept: bool, _close: bool, window: &mut Window, cx: &mut Context<Self>) {
        if accept && let Some(s) = &self.editor.settings {
            for id in s.inputs.keys().cloned().collect::<Vec<_>>() {
                self.save_text(&id, cx);
            }
        }
        let Some(s) = self.editor.settings.take() else { return };
        if s.draft.is_some() {
            self.rest = None;
        }
        if let Some(body) = s.ids.first().and_then(|id| self.tiles.get(id)) {
            body.read(cx).focus.clone().focus(window, cx);
        }
        cx.notify();
    }

    // The stage captures mouse and touch before the controls see them.
    pub(crate) fn in_setting_input(&self, p: Point<Pixels>) -> bool {
        self.editor
            .settings
            .as_ref()
            .is_some_and(|s| s.dragging.is_some() || s.boxes().any(|b| b.contains(&p)))
    }

    pub(crate) fn press_settings(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.in_setting_input(e.position) {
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
        let s = self.editor.settings.as_ref()?;
        let k = key.key.as_str();
        let row = s.focused(window, cx).and_then(|i| s.rows.get(i));
        match k {
            "escape" => self.finish_settings(false, true, window, cx),
            "tab" => s.tab(key.modifiers.shift, window, cx),
            "enter" if row.is_some_and(|r| matches!(r.control, Control::Text { .. })) => {
                let id = row?.id.clone();
                self.save_text(&id, cx);
            }
            "left" | "right" | "up" | "down" | "enter" | "space" => {
                let Some(row) = row else { return Some(false) };
                let backwards = matches!(k, "left" | "up");
                match &row.control {
                    Control::Colours(items) | Control::Segments(items) if !items.is_empty() => {
                        let index = items.iter().position(|i| i.selected).unwrap_or_default();
                        let next = (index + if backwards { items.len() - 1 } else { 1 }) % items.len();
                        self.change(items[next].action.clone(), cx);
                    }
                    _ => return Some(false),
                }
            }
            _ if row
                .is_some_and(|r| matches!(r.control, Control::Text { .. } | Control::Menu(_) | Control::Icon(_))) =>
            {
                return Some(false);
            }
            "z" if key.modifiers.control || key.modifiers.platform => return None,
            _ => return Some(false),
        }
        Some(true)
    }
}
