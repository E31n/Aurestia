//! Keystrokes use the same document operations as pointer releases.
use super::bar::{Action, Action::*, Menu};
use au_contracts::home::{EditOp, TileMove};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::t;
use gpui_kit::{Context, Keystroke, Window, point, px};

use super::{Edges, drag::translate, info, layout, settings};
use crate::{StageArea, stage::Stage};

impl Stage {
    pub(crate) fn editor_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.editor.sheet.open() {
            return self.sheet_key(key, window, cx);
        }
        if let Some(handled) = self.settings_key(key, window, cx) {
            return handled;
        }
        if self.bar_key(key, window, cx) {
            return true;
        }
        let k = key.key.as_str();
        let m = key.modifiers;
        let command = m.control || m.platform;
        self.settle_hero(cx);
        if command && k == "," {
            settings(&self.ui, cx);
            return true;
        }
        if command && k == "z" {
            self.history(m.shift, cx);
            return true;
        }
        if command && k == "v" && !m.shift && !m.alt {
            self.paste(None, cx);
            return true;
        }
        if !command && !m.alt && k == "escape" && self.editor.loose {
            if self.editor.dragging() || !self.editor.selected.is_empty() || self.editor.art.chosen {
                self.editor.bars.blur();
                self.editor.cancel();
                self.editor.selected.clear();
                self.editor.art.chosen = false;
                cx.notify();
            } else {
                self.toggle(cx);
            }
            return true;
        }
        if !command && !m.alt && k == "e" {
            self.toggle(cx);
            return true;
        }
        if !command && !m.alt && k == "a" {
            self.open_sheet(window, cx);
            return true;
        }
        if !self.editor.loose || m.alt {
            return false;
        }
        let Some(area) = self.area.clone() else { return false };
        if command {
            if k != "d" {
                return false;
            }
            self.duplicate(&area, cx);
        } else {
            match k {
                "delete" | "backspace" if self.editor.art.chosen => self.remove_hero(cx),
                "-" | "_" if self.editor.art.chosen => self.resize_hero(false, cx),
                "+" | "=" if self.editor.art.chosen => self.resize_hero(true, cx),
                "up" | "down" | "left" | "right" if self.editor.art.chosen => self.nudge_hero(k, cx),
                "h" => {
                    if !self.mirror_hero(cx) {
                        return false;
                    }
                }
                "delete" | "backspace" => self.remove_selected(&area, cx),
                "f" => self.turn_choice(cx),
                "enter" => self.open_settings(cx),
                "up" | "down" | "left" | "right" => self.nudge(&area, k, m.shift, cx),
                _ => return false,
            }
        }
        cx.notify();
        true
    }

    pub(super) fn run_control(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = self.area.clone() else { return };
        let menu = self.editor.bars.menu.take();
        let options = self.editor.settings.is_some();
        self.finish_settings(true, true, window, cx);
        self.editor.bars.blur();
        self.close_sheet(window, cx);
        self.settle_hero(cx);
        match action {
            Done | Change => self.toggle(cx),
            Add => self.open_sheet(window, cx),
            Themes => {
                self.ui.nav.go(
                    Route {
                        kind: RouteKind::Customise,
                        id: None,
                        text: None,
                    },
                    cx,
                );
            }
            Artwork(layer) => self.editor.bars.menu = Some(Menu::Art(layer)),
            Undo | Redo => self.history(action == Redo, cx),
            Options => {
                if !options {
                    self.open_settings(cx);
                }
            }
            Copy => self.duplicate(&area, cx),
            Front | Behind | Lock => self.arrange(&area, action, cx),
            Remove => self.remove_selected(&area, cx),
            Replace => self.open_characters(window, cx),
            Link(layer) => self.open_art_link(layer, window, cx),
            Paste(layer) => self.paste(Some(layer), cx),
            #[cfg(not(target_family = "wasm"))]
            BackgroundFile => self.choose_art_file(super::art::Layer::Background, cx),
            ResetBackground => self.reset_background(cx),
            Smaller | Larger => self.resize_hero(action == Larger, cx),
            Mirror => {
                self.mirror_hero(cx);
            }
            RemoveHero => self.remove_hero(cx),
            Edit | Delete => {
                if let Some(Menu::Context(_, Some(id))) = menu {
                    if action == Edit {
                        self.toggle(cx);
                        if let Some(body) = self.tiles.get(&id) {
                            body.read(cx).focus.clone().focus(window, cx);
                        }
                    }
                    self.editor.selected = vec![id];
                    if action == Delete {
                        self.remove_selected(&area, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    fn arrange(&mut self, area: &StageArea, action: Action, cx: &mut Context<Self>) {
        let home = self.ui.engine.slices().home.borrow().clone();
        let kind = area.kind;
        let tiles = &layout(&home.doc, kind).tiles;
        let mut group: Vec<_> = tiles
            .iter()
            .filter(|t| self.editor.selected.contains(&t.id))
            .cloned()
            .collect();
        let lock = group.iter().any(|t| !t.locked);
        if action == Front {
            group.reverse();
        }
        let mut index = 0;
        for mut tile in group {
            let (op, message) = if action == Lock {
                tile.locked = lock;
                (
                    EditOp::SetTile { layout: kind, tile },
                    if lock {
                        t!("editor.locked")
                    } else {
                        t!("editor.unlocked")
                    },
                )
            } else {
                if tile.locked {
                    continue;
                }
                let to = if action == Front {
                    tiles.len() - 1 - index
                } else {
                    index
                };
                index += 1;
                (
                    EditOp::Reorder {
                        layout: kind,
                        tile: tile.id,
                        to: to as u32,
                    },
                    t!("editor.reordered"),
                )
            };
            self.edit(kind, op, message, cx);
        }
    }

    fn nudge(&mut self, area: &StageArea, key: &str, resize: bool, cx: &mut Context<Self>) {
        let (dx, dy) = match key {
            "left" => (-1., 0.),
            "right" => (1., 0.),
            "up" => (0., -1.),
            _ => (0., 1.),
        };
        let slices = self.ui.engine.slices();
        let home = slices.home.borrow().clone();
        let widgets = slices.widgets.borrow().clone();
        let layout = layout(&home.doc, area.kind);
        let ids = &self.editor.selected;
        let steps = if resize {
            let edges = Edges((dx != 0.) as i8, (dy != 0.) as i8);
            layout
                .tiles
                .iter()
                .filter(|t| ids.contains(&t.id) && !t.locked)
                .map(|t| {
                    let (rect, _) = edges.pull(t.rect, point(px(dx), px(dy)), 1., area.kind, info(&widgets, &t.widget));
                    TileMove { id: t.id.clone(), rect }
                })
                .collect()
        } else {
            translate(layout, area.kind, ids, dx, dy)
        };
        self.move_tiles(area, steps, resize, cx);
    }

    fn duplicate(&mut self, area: &StageArea, cx: &mut Context<Self>) {
        let home = self.ui.engine.slices().home.borrow().clone();
        let layout = layout(&home.doc, area.kind);
        let Some(mut tile) = layout
            .tiles
            .iter()
            .find(|t| self.editor.selected.contains(&t.id))
            .cloned()
        else {
            return;
        };
        tile.id = super::room::unique_id(layout, &tile.widget);
        tile.locked = false;
        tile.rect = super::room::free(layout, area.kind, tile.rect);
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        let name = super::name(&widgets, &tile);
        self.editor.selected = vec![tile.id.clone()];
        self.edit(
            area.kind,
            EditOp::AddTile {
                layout: area.kind,
                tile,
            },
            au_ui_kit::t!("editor.duplicated", name = name.as_str()),
            cx,
        );
    }
}
