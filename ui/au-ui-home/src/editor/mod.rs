//! The stage owns a single editing session. Only completed gestures reach the engine.
mod art;
pub(crate) mod bar;
mod chip;
mod drag;
mod fit;
mod keys;
mod paint;
mod resize;
mod room;
mod sheet;
mod spacing;

use au_contracts::engine::{HomeIntent, Intent, WidgetsSlice};
use au_contracts::home::{EditOp, HomeDoc, Layout, LayoutKind, Tile, TileMove};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::widget::WidgetInfo;
use au_home::edit::apply;
use au_ui_kit::{Command, Registry, UiCx, t};
use gpui_kit::{App, Bounds, Context, Entity, Pixels, Point, SharedString};

use crate::stage::Stage;
use crate::{StageArea, TileBody};

pub use fit::fit;
use resize::Edges;
pub use room::make_room;
pub use spacing::snap_with_spacing;

type At = Point<Pixels>;
type BoxPx = Bounds<Pixels>;

pub fn register(reg: &mut Registry) {
    reg.command(Command {
        id: "home.settings",
        title: "editor.settings",
        section: "stage.title",
        keys: &["ctrl-,"],
        widgets: None,
        run: settings,
    });
}

pub(crate) fn settings(ui: &UiCx, cx: &mut App) {
    ui.nav.go(
        Route {
            kind: RouteKind::Settings,
            id: None,
            text: None,
        },
        cx,
    );
}

pub(crate) fn layout(doc: &HomeDoc, kind: LayoutKind) -> &Layout {
    if kind == LayoutKind::Portrait {
        &doc.layouts.portrait
    } else {
        &doc.layouts.landscape
    }
}

pub(crate) fn info<'a>(widgets: &'a WidgetsSlice, id: &str) -> Option<&'a WidgetInfo> {
    widgets.installed.iter().find(|i| i.id.0 == id)
}

fn name(widgets: &WidgetsSlice, tile: &Tile) -> String {
    info(widgets, &tile.widget).map_or_else(|| tile.widget.clone(), |i| i.name.clone())
}

#[derive(Default)]
pub(crate) struct Editor {
    pub(crate) loose: bool,
    grip: Option<BoxPx>,
    pub(crate) viewport: BoxPx,
    pub(crate) settings: Option<crate::tile_settings::Cluster>,
    pub(crate) selected: Vec<String>,
    drag: Option<drag::Drag>,
    sheet: sheet::Sheet,
    bars: bar::Bars,
    art: art::Art,
    chip: Option<chip::Chip>,
    departing: Vec<(BoxPx, Entity<TileBody>)>,
    removed_at: u64,
    pointer: Option<At>,
    seeded: Option<String>,
    copied: Option<String>,
    orientation: Option<LayoutKind>,
    announcement: Option<SharedString>,
}

impl Editor {
    pub(crate) fn close(&mut self, ui: &UiCx) {
        self.loose = false;
        self.bars = bar::Bars::default();
        self.cancel();
        self.send_unsent(ui);
        self.art.cancel_import();
        self.art.chosen = false;
        self.selected.clear();
        self.departing.clear();
        self.sheet.clear(ui);
        self.announcement = None;
    }

    pub(crate) fn inside(&self, p: At) -> bool {
        self.viewport.contains(&p)
    }

    pub(crate) fn sky_press(&self) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|d| matches!(d.source, drag::Source::Sky(_)))
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn has_overlay(&self) -> bool {
        self.sheet.open() || self.settings.is_some()
    }

    pub(crate) fn cancel(&mut self) {
        self.settings = None;
        if self
            .drag
            .take()
            .is_some_and(|d| matches!(d.source, drag::Source::Hero(_)))
        {
            self.art.forget();
        }
    }

    pub(crate) fn lifted(&self, id: &str) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|d| d.moving() && d.moves.iter().any(|m| m.id == id))
            && self.selected.iter().any(|s| s == id)
    }

    pub(crate) fn prepare(&mut self, area: &StageArea, viewport: BoxPx) {
        self.viewport = viewport;
        if self.orientation.replace(area.kind).is_some_and(|old| old != area.kind) {
            self.cancel();
            self.selected.clear();
        }
        if self.drag.as_ref().is_some_and(|d| d.area.bounds != area.bounds) {
            self.cancel();
        }
    }

    fn protected(&self, area: &StageArea) -> Vec<BoxPx> {
        area.tiles
            .iter()
            .filter(|t| self.selected.contains(&t.id))
            .map(|t| t.bounds)
            .chain(self.settings.iter().flat_map(|s| s.boxes()))
            .collect()
    }
}

impl Stage {
    pub(crate) fn toggle(&mut self, cx: &mut Context<Self>) {
        self.settle_hero(cx);
        self.scene.cancel();
        self.input = Default::default();
        if self.editor.loose {
            self.editor.close(&self.ui);
        } else {
            self.editor.loose = true;
        }
        self.rest = None;
        cx.notify();
    }

    /// `false`: it would change nothing, so nothing was sent.
    pub(crate) fn edit(&mut self, kind: LayoutKind, op: EditOp, message: SharedString, cx: &mut Context<Self>) -> bool {
        let home = self.ui.engine.slices().home.borrow().clone();
        let Ok(next) = apply(&home.doc, &op) else { return false };
        if next == *home.doc {
            return false;
        }
        let send = |op| self.ui.engine.dispatch(Intent::Home(HomeIntent::Edit { op }));
        let id = &home.doc.id;
        // The pictures belong to both layouts. The first change of a tile fills the other one.
        let pictures = matches!(op, EditOp::SetHero { .. } | EditOp::SetScene { .. });
        if !pictures && self.editor.seeded.as_ref() != Some(id) {
            let other = if kind == LayoutKind::Portrait {
                LayoutKind::Landscape
            } else {
                LayoutKind::Portrait
            };
            if layout(&home.doc, other).tiles.is_empty() {
                // AddTile is the only insertion in the wire contract. Send these first so
                // the first Undo still undoes the gesture the person just made.
                for tile in fit(layout(&next, kind), other).tiles {
                    send(EditOp::AddTile { layout: other, tile });
                }
            }
            self.editor.seeded = Some(id.clone());
        }
        send(op);
        let message = if home.copy_on_edit && self.editor.copied.as_ref() != Some(id) {
            self.editor.copied = Some(id.clone());
            t!("editor.copy")
        } else {
            message
        };
        self.show_chip(message, cx);
        true
    }

    fn move_tiles(&mut self, area: &StageArea, tiles: Vec<TileMove>, resizing: bool, cx: &mut Context<Self>) {
        if tiles.is_empty() {
            return;
        }
        let slices = self.ui.engine.slices();
        let home = slices.home.borrow().clone();
        let widgets = slices.widgets.borrow().clone();
        let Some(tile) = layout(&home.doc, area.kind).tiles.iter().find(|t| t.id == tiles[0].id) else {
            return;
        };
        let label = if self.editor.selected.len() > 1 {
            t!("editor.group", count = self.editor.selected.len().to_string()).to_string()
        } else {
            name(&widgets, tile)
        };
        let message = if resizing {
            t!("editor.resized", name = label.as_str())
        } else {
            t!("editor.moved", name = label.as_str())
        };
        self.edit(
            area.kind,
            EditOp::MoveTiles {
                layout: area.kind,
                tiles,
            },
            message,
            cx,
        );
    }

    fn remove_selected(&mut self, area: &StageArea, cx: &mut Context<Self>) {
        let slices = self.ui.engine.slices();
        let home = slices.home.borrow().clone();
        let widgets = slices.widgets.borrow().clone();
        let selected: Vec<_> = layout(&home.doc, area.kind)
            .tiles
            .iter()
            .filter(|t| !t.locked && self.editor.selected.contains(&t.id))
            .collect();
        let Some(first) = selected.first() else { return };
        let label = if selected.len() == 1 {
            name(&widgets, first)
        } else {
            t!("editor.group", count = selected.len().to_string()).to_string()
        };
        let tiles: Vec<_> = selected.iter().map(|t| t.id.clone()).collect();
        self.editor.departing = area
            .tiles
            .iter()
            .filter(|p| tiles.contains(&p.id))
            .filter_map(|p| Some((p.bounds, self.tiles.get(&p.id)?.clone())))
            .collect();
        self.editor.removed_at = self.ui.engine.mono_ms();
        self.editor.selected.clear();
        self.edit(
            area.kind,
            EditOp::RemoveTiles {
                layout: area.kind,
                tiles,
            },
            t!("editor.removed", name = label.as_str()),
            cx,
        );
    }
}

// HOM-16 owns the two planes behind the tiles and the view of every lobby.
fn drag_scene(_area: &StageArea, _from: At, _to: At) {}
fn zoom_out(_area: &StageArea) {}
