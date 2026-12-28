//! The same rectangles drive pointer capture, keyboard traversal and drawing.
use super::{At, BoxPx, Editor, art::Layer, layout};
use crate::{Hit, StageArea, area::at, stage::Stage};
use au_contracts::engine::HomeSlice;
use au_contracts::home::Layout;
use au_ui_kit::{
    IconName, Tokens,
    controls::{Disableable as _, icon_button},
    motion::{Preset, spring},
    t,
};
use gpui_kit::component::{Icon, tooltip::Tooltip};
use gpui_kit::{
    AccessibleAction, Context, Div, FocusHandle, InteractiveElement as _, Keystroke, MouseButton, MouseDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point, px, size,
    text,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Add,
    Themes,
    Artwork(Layer),
    Undo,
    Redo,
    Done,
    Options,
    Copy,
    Front,
    Behind,
    Lock,
    Remove,
    Replace,
    Link(Layer),
    Paste(Layer),
    #[cfg(not(target_family = "wasm"))]
    BackgroundFile,
    ResetBackground,
    Smaller,
    Larger,
    Mirror,
    RemoveHero,
    Edit,
    Delete,
    Change,
}

use Action::*;

impl Action {
    fn spec(self, locked: bool) -> (&'static str, IconName, SharedString) {
        match self {
            Add => ("editor-add", IconName::WidgetPlus, t!("editor.add")),
            Themes => ("editor-themes", IconName::Palette, t!("editor.themes")),
            Artwork(Layer::Character) => ("editor-character-menu", IconName::User, t!("editor.character-menu")),
            Artwork(Layer::Background) => ("editor-background", IconName::Gallery, t!("editor.background")),
            Undo => ("bar-undo", IconName::UndoLeft, t!("editor.undo")),
            Redo => ("bar-redo", IconName::UndoRight, t!("editor.redo")),
            Done => ("editor-done", IconName::Check, t!("editor.done")),
            Options => ("tile-options", IconName::Settings, t!("editor.options")),
            Copy => ("tile-copy", IconName::Copy, t!("editor.duplicate")),
            Front => ("tile-front", IconName::LayersArrowUp, t!("editor.front")),
            Behind => ("tile-behind", IconName::LayersArrowDown, t!("editor.behind")),
            Lock => (
                "tile-lock",
                if locked { IconName::Lock } else { IconName::LockUnlocked },
                t!("editor.lock"),
            ),
            Remove => ("tile-remove", IconName::TrashBinMinimalistic, t!("editor.remove")),
            Replace => ("editor-replace", IconName::Refresh, t!("editor.replace")),
            Link(Layer::Character) => ("character-link", IconName::Link, t!("editor.paste-link")),
            Link(Layer::Background) => ("background-link", IconName::Link, t!("editor.paste-link")),
            Paste(Layer::Character) => ("character-paste", IconName::ClipboardPaste, t!("editor.paste")),
            Paste(Layer::Background) => ("background-paste", IconName::ClipboardPaste, t!("editor.paste")),
            #[cfg(not(target_family = "wasm"))]
            BackgroundFile => ("background-file", IconName::Folder, t!("editor.from-file")),
            ResetBackground => ("background-reset", IconName::History, t!("editor.reset-background")),
            Smaller => ("character-smaller", IconName::Minus, t!("editor.smaller")),
            Larger => ("character-larger", IconName::Add, t!("editor.larger")),
            Mirror => ("editor-mirror", IconName::FlipHorizontal, t!("editor.mirror")),
            RemoveHero => (
                "character-remove",
                IconName::TrashBinMinimalistic,
                t!("editor.remove-character"),
            ),
            Edit => ("menu-edit", IconName::Pen, t!("editor.edit")),
            Delete => ("menu-remove", IconName::TrashBinMinimalistic, t!("editor.delete")),
            Change => ("menu-change", IconName::Settings, t!("editor.change")),
        }
    }
}

struct Control {
    action: Action,
    bounds: BoxPx,
    focus: FocusHandle,
}

pub(super) enum Menu {
    Context(At, Option<String>),
    Art(Layer),
    Character(At),
}

#[derive(Default)]
pub(super) struct Bars {
    pub menu: Option<Menu>,
    plates: Vec<BoxPx>,
    controls: Vec<Control>,
    current: Option<Action>,
    // Keep the other art button clickable while keyboard focus is confined to the popup.
    switch_art: Option<(BoxPx, Layer)>,
}

pub(crate) fn bottom(view: BoxPx) -> BoxPx {
    let width = if view.size.width < px(760.) { 320. } else { 668. };
    let w = px(width).min((view.size.width - px(12.)).max(px(1.)));
    BoxPx {
        origin: point(view.center().x - w / 2., view.bottom() - px(64.)),
        size: size(w, px(48.)),
    }
}

fn toolbar(view: BoxPx, tiles: &[BoxPx], avoid: &[BoxPx]) -> Option<BoxPx> {
    let first = *tiles.first()?;
    let group = tiles.iter().fold(first, |b, r| {
        BoxPx::from_corners(
            point(b.origin.x.min(r.origin.x), b.origin.y.min(r.origin.y)),
            point(b.right().max(r.right()), b.bottom().max(r.bottom())),
        )
    });
    let width = px(if tiles.len() > 1 { 300. } else { 224. }).min(view.size.width);
    let x = (group.center().x - width / 2.)
        .max(view.origin.x)
        .min(view.right() - width);
    let y = (group.center().y - px(20.))
        .max(view.origin.y)
        .min(view.bottom() - px(40.));
    let mut places = vec![
        point(x, group.origin.y - px(56.)),
        point(x, group.bottom() + px(16.)),
        point(group.right() + px(16.), y),
        point(group.origin.x - width - px(16.), y),
    ];
    for b in avoid {
        places.extend([point(x, b.origin.y - px(48.)), point(x, b.bottom() + px(8.))]);
    }
    places.extend([
        view.origin,
        point(view.right() - width, view.origin.y),
        point(view.origin.x, view.bottom() - px(40.)),
        point(view.right() - width, view.bottom() - px(40.)),
    ]);
    places
        .into_iter()
        .map(|origin| BoxPx {
            origin,
            size: size(width, px(40.)),
        })
        .find(|b| {
            b.origin.x >= view.origin.x
                && b.origin.y >= view.origin.y
                && b.right() <= view.right()
                && b.bottom() <= view.bottom()
                && !tiles.iter().chain(avoid).any(|r| r.intersects(b))
        })
}

fn plate(b: BoxPx, view: BoxPx, t: &Tokens) -> Div {
    at(b, view)
        .rounded(px(16.))
        .bg(t.sheet_strong)
        .shadow_md()
        .text_color(t.ink)
        .text_size(px(14.))
}

struct Face {
    action: Action,
    bounds: BoxPx,
    words: bool,
    enabled: bool,
    on: bool,
}

impl Bars {
    pub fn boxes(&self) -> impl Iterator<Item = BoxPx> + '_ {
        self.plates.iter().copied()
    }

    pub fn blur(&mut self) {
        self.current = None;
    }

    fn button(&mut self, face: Face, panel: BoxPx, old: &[Control], cx: &mut Context<Stage>) -> Div {
        let Face {
            action,
            bounds,
            words,
            enabled,
            on,
        } = face;
        let (id, icon, label) = action.spec(on);
        let t = *Tokens::get(cx);
        let mut slot = at(bounds, panel).debug_selector(|| id.into());
        if !enabled && words {
            return slot
                .flex()
                .items_center()
                .px(px(10.))
                .gap(px(7.))
                .opacity(0.5)
                .child(Icon::new(icon).size(px(18.)))
                .child(text!(label));
        }
        if !enabled {
            return slot
                .flex()
                .items_center()
                .justify_center()
                .child(icon_button(id, icon, label).disabled(true));
        }
        let focus = old
            .iter()
            .find(|c| c.action == action)
            .map_or_else(|| cx.focus_handle(), |c| c.focus.clone());
        self.controls.push(Control {
            action,
            bounds,
            focus: focus.clone(),
        });
        let page = cx.weak_entity();
        let tip = label.clone();
        let mut button = div()
            .id(id)
            .track_focus(&focus)
            .role(if action == Lock { Role::Switch } else { Role::Button })
            .aria_label(label.clone())
            .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                let _ = page.update(cx, |s, cx| s.run_control(action, window, cx));
            })
            .size_full()
            .cursor_pointer()
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap(px(7.))
            .whitespace_nowrap();
        if action == Mirror {
            button = button.aria_keyshortcuts("H");
        }
        if matches!(action, Lock | Options | Artwork(_) | Add | Mirror) {
            button = button.aria_toggled(on.into());
        }
        if words && panel.size.height > px(48.) {
            button = button.px(px(10.));
        } else {
            button = button
                .justify_center()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
        }
        if action == Done {
            button = button.bg(t.accent_fill()).text_color(t.accent_ink);
        } else if on {
            button = button.bg(t.accent_soft_fill()).text_color(t.accent_soft_ink);
        } else {
            button = button.hover(move |s| s.bg(t.hover));
        }
        if self.current == Some(action) {
            slot = slot.rounded(px(11.)).bg(t.focus.opacity(0.3));
            button = button.border_2().border_color(t.focus);
        }
        if action != Done {
            button = button.child(Icon::new(icon).size(px(18.)));
        }
        if words {
            button = button.child(text!(label));
        }
        slot.child(button)
    }

    fn main_bar(&mut self, b: BoxPx, home: &HomeSlice, adding: bool, old: &[Control], cx: &mut Context<Stage>) -> Div {
        let compact = b.size.width < px(668.);
        let mut row = div().absolute().inset_0();
        let mut x = b.origin.x + px(6.);
        let widths = if compact {
            [40., 40., 40., 40., 40., 40., 68.]
        } else {
            [122., 112., 128., 138., 40., 40., 76.]
        };
        let scale = (b.size.width.as_f32() - 12.) / widths.iter().sum::<f32>();
        let actions = [
            Add,
            Themes,
            Artwork(Layer::Character),
            Artwork(Layer::Background),
            Undo,
            Redo,
            Done,
        ];
        for (action, w) in actions.into_iter().zip(widths) {
            let width = px(w) * scale;
            let face = Face {
                action,
                bounds: BoxPx {
                    origin: point(x, b.origin.y + px(6.)),
                    size: size(width, px(36.)),
                },
                words: action == Done || !compact && matches!(action, Add | Themes | Artwork(_)),
                enabled: match action {
                    Undo => home.can_undo,
                    Redo => home.can_redo,
                    _ => true,
                },
                on: match action {
                    Add => adding,
                    Artwork(layer) => matches!(self.menu, Some(Menu::Art(active)) if active == layer),
                    _ => false,
                },
            };
            row = row.child(self.button(face, b, old, cx));
            x += width;
        }
        row
    }

    fn tile_bar(
        &mut self,
        b: BoxPx,
        locked: bool,
        options: bool,
        count: usize,
        old: &[Control],
        cx: &mut Context<Stage>,
    ) -> Div {
        let mut row = div().absolute().inset_0();
        let mut x = b.origin.x + px(4.);
        if count > 1 {
            row = row.child(
                div()
                    .absolute()
                    .left(px(12.))
                    .h_full()
                    .flex()
                    .items_center()
                    .child(text!(t!("editor.group", count = count.to_string()))),
            );
            x += px(76.);
        }
        let w = (b.right() - px(4.) - x) / 6.;
        for action in [Options, Copy, Front, Behind, Lock, Remove] {
            let face = Face {
                action,
                bounds: BoxPx {
                    origin: point(x, b.origin.y + px(4.)),
                    size: size(w, px(32.)),
                },
                words: false,
                enabled: !locked || matches!(action, Lock | Copy),
                on: action == Lock && locked || action == Options && options,
            };
            row = row.child(self.button(face, b, old, cx));
            x += w;
        }
        row
    }

    fn popup(
        &mut self,
        v: BoxPx,
        layout: &Layout,
        hero: bool,
        old: &[Control],
        cx: &mut Context<Stage>,
    ) -> Option<Div> {
        let mut locked = false;
        let w = px(if matches!(self.menu, Some(Menu::Art(_))) {
            272.
        } else {
            252.
        })
        .min(v.size.width);
        self.switch_art = None;
        let (p, actions) = match self.menu.as_ref()? {
            Menu::Art(layer) => {
                self.switch_art = self.controls.iter().find_map(|c| match c.action {
                    Artwork(other) if other != *layer => Some((c.bounds, other)),
                    _ => None,
                });
                let items = match layer {
                    Layer::Character => {
                        let mut items = vec![Replace, Link(*layer), Paste(*layer)];
                        if hero {
                            items.extend([Smaller, Larger, Mirror, RemoveHero]);
                        }
                        items
                    }
                    Layer::Background => vec![
                        #[cfg(not(target_family = "wasm"))]
                        BackgroundFile,
                        Link(*layer),
                        Paste(*layer),
                        ResetBackground,
                    ],
                };
                let center = self
                    .controls
                    .iter()
                    .find(|c| c.action == Artwork(*layer))
                    .map_or(v.center().x, |c| c.bounds.center().x);
                (
                    point(center - w / 2., bottom(v).origin.y - px(20. + 36. * items.len() as f32)),
                    items,
                )
            }
            Menu::Character(p) => (*p, vec![Replace, Smaller, Larger, Mirror, RemoveHero]),
            Menu::Context(p, Some(id)) => {
                locked = layout.tiles.iter().any(|t| t.id == *id && t.locked);
                (*p, vec![Edit, Delete, Change])
            }
            Menu::Context(p, None) => (*p, vec![Change, Add, Themes]),
        };
        let h = px(12. + 36. * actions.len() as f32);
        let origin = point(
            p.x.min(v.right() - w).max(v.origin.x),
            p.y.min(v.bottom() - h).max(v.origin.y),
        );
        let b = BoxPx {
            origin,
            size: size(w, h),
        };
        self.plates.push(b);
        self.controls.clear();
        let mut menu = plate(b, v, Tokens::get(cx)).debug_selector(|| "editor-menu".into());
        for (i, action) in actions.into_iter().enumerate() {
            let bounds = BoxPx {
                origin: origin + point(px(6.), px(6. + 36. * i as f32)),
                size: size(w - px(12.), px(36.)),
            };
            menu = menu.child(self.button(
                Face {
                    action,
                    bounds,
                    words: true,
                    enabled: action != Delete || !locked,
                    on: false,
                },
                b,
                old,
                cx,
            ));
        }
        Some(menu)
    }
}
impl Editor {
    pub(super) fn draw_bars(
        &mut self,
        area: &StageArea,
        home: &HomeSlice,
        animate: bool,
        window: &mut Window,
        cx: &mut Context<Stage>,
    ) -> Div {
        let v = self.viewport;
        let t = *Tokens::get(cx);
        let bars = &mut self.bars;
        let old = std::mem::take(&mut bars.controls);
        bars.plates.clear();
        let mut layer = div().absolute().inset_0();
        let doc = layout(&home.doc, area.kind);
        let selected: Vec<_> = area
            .tiles
            .iter()
            .filter(|p| self.selected.contains(&p.id))
            .map(|p| p.bounds)
            .collect();
        let visible =
            self.loose && !selected.is_empty() && !self.sheet.open() && !self.drag.as_ref().is_some_and(|d| d.active);
        let mut appear = |key: &'static str, on: bool| {
            if animate {
                spring(key, if on { 1. } else { 0. }, Preset::Snappy, window, cx).clamp(0., 1.)
            } else {
                1.
            }
        };
        let main_alpha = appear("editor-main", self.loose);
        let tile_alpha = appear("editor-selection", visible);
        if self.loose {
            let b = bottom(v);
            bars.plates.push(b);
            let mut main = plate(b, v, &t)
                .debug_selector(|| "editor-bar".into())
                .opacity(main_alpha);
            if let Some(d) = &self.drag
                && d.moving()
            {
                let label = t!("editor.drop-remove");
                let mut bin = div()
                    .id("remove-drop")
                    .role(Role::Status)
                    .aria_label(label.clone())
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .rounded(px(16.))
                    .child(Icon::new(IconName::TrashBinMinimalistic).size(px(18.)))
                    .child(text!(label));
                if b.contains(&d.to) {
                    bin = bin.bg(t.danger).text_color(t.accent_ink);
                }
                main = main.child(bin);
            } else {
                main = main.child(bars.main_bar(b, home, self.sheet.adding(), &old, cx));
            }
            layer = layer.child(main);
            let avoid: Vec<_> = std::iter::once(b)
                .chain(self.settings.iter().flat_map(|s| s.boxes()))
                .collect();
            if self.art.chosen
                && !self.sheet.open()
                && bars.menu.is_none()
                && !self.drag.as_ref().is_some_and(|d| d.active)
                && let Some(hero) = self.art.hero(&home.doc)
                && let Some(frame) = area.character.map(|b| b.intersect(&v)).filter(|b| !b.is_empty())
            {
                let width = px(208.).min(v.size.width);
                let mut panel = BoxPx {
                    origin: point(
                        (frame.right() - width - px(8.)).max(v.origin.x),
                        (frame.origin.y + px(8.)).min(b.origin.y - px(48.)).max(v.origin.y),
                    ),
                    size: size(width, px(40.)),
                };
                let taken = |x| {
                    let place = BoxPx {
                        origin: point(x, panel.origin.y),
                        size: panel.size,
                    };
                    self.grip
                        .iter()
                        .chain(area.tiles.iter().map(|t| &t.bounds))
                        .any(|b| b.intersects(&place))
                };
                let left = frame.origin.x.max(v.origin.x);
                let steps = ((panel.origin.x - left) / px(8.)).max(0.) as usize;
                if let Some(x) = (0..=steps)
                    .map(|i| panel.origin.x - px(8.) * i as f32)
                    .find(|x| !taken(*x))
                {
                    panel.origin.x = x;
                }
                bars.plates.push(panel);
                let mut row = plate(panel, v, &t).debug_selector(|| "character-bar".into());
                let actions = [Smaller, Larger, Replace, Mirror, RemoveHero];
                let w = (width - px(8.)) / actions.len() as f32;
                for (i, action) in actions.into_iter().enumerate() {
                    let face = Face {
                        action,
                        bounds: BoxPx {
                            origin: panel.origin + point(px(4.) + w * i as f32, px(4.)),
                            size: size(w, px(32.)),
                        },
                        words: false,
                        enabled: true,
                        on: action == Mirror && hero.flip,
                    };
                    row = row.child(bars.button(face, panel, &old, cx));
                }
                layer = layer.child(row);
            }
            if visible && let Some(b) = toolbar(v, &selected, &avoid) {
                bars.plates.push(b);
                let locked = doc
                    .tiles
                    .iter()
                    .filter(|t| self.selected.contains(&t.id))
                    .all(|t| t.locked);
                let row = bars.tile_bar(b, locked, self.settings.is_some(), selected.len(), &old, cx);
                layer = layer.child(
                    plate(b, v, &t)
                        .debug_selector(|| "tile-bar".into())
                        .opacity(tile_alpha)
                        .child(row),
                );
            }
        }
        layer.children(bars.popup(v, doc, home.doc.hero.is_some(), &old, cx))
    }
}

impl Stage {
    pub(crate) fn dismiss_menu(&mut self, cx: &mut Context<Self>) {
        if self.editor.bars.menu.take().is_some() {
            self.editor.bars.blur();
            cx.notify();
        }
    }

    pub(super) fn press_bar(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let pos = e.position;
        let bars = &mut self.editor.bars;
        bars.blur();
        if e.button == MouseButton::Right {
            let Some(hit) = self.area.as_ref().and_then(|a| a.hit(pos, false)) else {
                return false;
            };
            let menu = match hit {
                Hit::Character => Menu::Character(pos),
                Hit::Tile { id, .. } if !self.editor.loose => Menu::Context(pos, Some(id.to_owned())),
                Hit::Scene if !self.editor.loose => Menu::Context(pos, None),
                _ => return false,
            };
            self.scene.cancel();
            bars.menu = Some(menu);
            cx.notify();
            return true;
        }
        if bars.menu.is_none() && !bars.plates.iter().any(|b| b.contains(&pos)) {
            return false;
        }
        if e.button == MouseButton::Left
            && let Some(c) = bars.controls.iter().find(|c| c.bounds.contains(&pos))
        {
            let action = c.action;
            self.run_control(action, window, cx);
        } else if e.button == MouseButton::Left
            && let Some((bounds, layer)) = bars.switch_art
            && bounds.contains(&pos)
        {
            self.run_control(Artwork(layer), window, cx);
        } else {
            self.dismiss_menu(cx);
        }
        true
    }

    pub(super) fn bar_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let k = key.key.as_str();
        let bars = &mut self.editor.bars;
        let menu = bars.menu.is_some();
        if k == "v"
            && (key.modifiers.control || key.modifiers.platform)
            && !key.modifiers.shift
            && !key.modifiers.alt
            && let Some(Menu::Art(layer)) = bars.menu
        {
            self.run_control(Paste(layer), window, cx);
            return true;
        }
        if menu && k == "escape" {
            self.dismiss_menu(cx);
            return true;
        }
        if matches!(k, "enter" | "space") {
            let action = bars
                .current
                .or_else(|| bars.controls.first().filter(|_| menu).map(|c| c.action));
            if let Some(action) = action {
                self.run_control(action, window, cx);
                return true;
            }
        }
        if !(k == "tab" || menu && matches!(k, "up" | "down")) {
            return menu;
        }
        if !self.editor.loose && !menu {
            return false;
        }
        let Some(area) = &self.area else { return false };
        let mut tiles: Vec<_> = if menu { Vec::new() } else { area.tiles.iter().collect() };
        tiles.sort_by_key(|t| t.reading_order);
        let n = tiles.len() + bars.controls.len();
        if n == 0 {
            return true;
        }
        let current = bars
            .controls
            .iter()
            .position(|c| bars.current == Some(c.action))
            .map(|i| tiles.len() + i)
            .or_else(|| tiles.iter().position(|t| self.editor.selected.contains(&t.id)));
        let back = key.modifiers.shift || k == "up";
        let next = if back {
            (current.unwrap_or(if tiles.is_empty() { n } else { tiles.len() }) + n - 1) % n
        } else {
            current.map_or(0, |i| (i + 1) % n)
        };
        if let Some(tile) = tiles.get(next) {
            bars.blur();
            self.editor.art.chosen = false;
            self.editor.selected = vec![tile.id.clone()];
            if let Some(body) = self.tiles.get(&tile.id) {
                body.read(cx).focus.clone().focus(window, cx);
            }
        } else {
            let control = &bars.controls[next - tiles.len()];
            bars.current = Some(control.action);
            control.focus.focus(window, cx);
        }
        cx.notify();
        true
    }
}
