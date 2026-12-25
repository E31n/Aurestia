//! Keystrokes use the same document operations as pointer releases.
use au_contracts::home::{EditOp, TileMove};
use gpui_kit::{Context, Keystroke, Window, point, px};

use super::{Edges, drag::translate, info, layout, settings};
use crate::{StageArea, stage::Stage};

impl Stage {
    pub(crate) fn editor_key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(handled) = self.settings_key(key, window, cx) {
            return handled;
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
            self.paste(cx);
            return true;
        }
        if !command && !m.alt && (k == "escape" && self.editor.loose || k == "e" && !self.editor.hand.raised) {
            self.toggle(cx);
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
        } else if self.editor.hand.raised && k != "tab" {
            let widgets = self.ui.engine.slices().widgets.borrow().clone();
            if k == "enter" {
                if let Some(i) = self.editor.hand.current(&widgets) {
                    self.add(&area, &i.id.0, None, cx);
                    self.editor.hand.lower();
                }
            } else {
                self.editor.hand.key(key, &widgets);
            }
        } else {
            match k {
                "tab" => {
                    self.editor.hand.lower();
                    let mut order: Vec<_> = area.tiles.iter().collect();
                    order.sort_by_key(|t| t.reading_order);
                    let n = order.len();
                    if n > 0 {
                        let current = order.iter().position(|t| self.editor.selected.contains(&t.id));
                        let next = if m.shift {
                            (current.unwrap_or(0) + n - 1) % n
                        } else {
                            current.map_or(0, |i| (i + 1) % n)
                        };
                        let id = &order[next].id;
                        self.editor.art.chosen = false;
                        self.editor.selected = vec![id.clone()];
                        if let Some(body) = self.tiles.get(id) {
                            body.read(cx).focus.clone().focus(window, cx);
                        }
                    }
                }
                "a" => self.editor.hand.raised = true,
                "delete" | "backspace" if self.editor.art.chosen => self.remove_hero(cx),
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
        tile.id = super::hand::unique_id(layout, &tile.widget);
        tile.locked = false;
        tile.rect = super::hand::free(layout, area.kind, tile.rect);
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
