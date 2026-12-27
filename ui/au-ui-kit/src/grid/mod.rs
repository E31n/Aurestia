//! Grids of covers.

mod selection;
mod source;
pub(crate) use selection::CoverChoice;
pub use selection::CoverSelection;
mod state;

use std::rc::Rc;

use gpui_kit::{App, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, Styled, Window, div};

pub use self::source::{AlbumSource, ArtistSource, GridItem, GridPage, GridSource};
use self::state::{DEFAULT_TILE, GridState, OnTotal};
use crate::registry::{Registry, UiCx};

pub fn register(_: &mut Registry) {}

/// Albums or artists as a virtual grid of covers, as many columns as fit, with a tile size the user can change.
#[derive(IntoElement)]
pub struct CoverGrid {
    ui: UiCx,
    source: Rc<dyn GridSource>,
    name: String,
    tile_width: f32,
    on_total: Option<OnTotal>,
}

impl CoverGrid {
    pub fn new(source: impl GridSource, cx: &UiCx) -> Self {
        let name = source.name().to_owned();
        Self {
            ui: cx.clone(),
            source: Rc::new(source),
            name,
            tile_width: DEFAULT_TILE,
            on_total: None,
        }
    }

    /// The starting tile width, before a saved size is read. Clamped to 140 to 260 px.
    pub fn tile_width(mut self, width: Pixels) -> Self {
        self.tile_width = width.as_f32().clamp(140.0, 260.0);
        self
    }

    /// Called whenever a page answer reports a total for the current source.
    pub fn on_total(mut self, on_total: impl Fn(u32, &mut App) + 'static) -> Self {
        self.on_total = Some(Rc::new(on_total));
        self
    }
}

impl RenderOnce for CoverGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = self.ui;
        let source = self.source;
        let name = self.name;
        let tile_width = self.tile_width;
        let on_total = self.on_total;
        let source_key = source.key();
        let key: ElementId = format!("cover-grid:{name}").into();
        let state = window.use_keyed_state::<GridState>(key, cx, {
            let ui = ui.clone();
            let source = source.clone();
            let source_key = source_key.clone();
            let name = name.clone();
            let on_total = on_total.clone();
            move |window, cx| GridState::new(ui, source, source_key, name, tile_width, on_total, window, cx)
        });
        state.update(cx, |grid, cx| {
            grid.set_on_total(on_total);
            if grid.source_key() != source_key {
                grid.set_source(source, source_key, cx);
            }
        });
        div().size_full().child(state)
    }
}
