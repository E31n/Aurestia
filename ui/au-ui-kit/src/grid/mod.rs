//! Grids of covers.

mod source;
mod state;

use std::rc::Rc;

use gpui_kit::{App, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, Styled, Window, div};

pub use self::source::{AlbumSource, ArtistSource, GridItem, GridPage, GridSource};
use self::state::{DEFAULT_TILE, GridState};
use crate::registry::{Registry, UiCx};

pub fn register(_: &mut Registry) {}

/// Albums or artists as a virtual grid of covers, as many columns as fit, with a tile size the user can change.
#[derive(IntoElement)]
pub struct CoverGrid {
    ui: UiCx,
    source: Rc<dyn GridSource>,
    name: String,
    tile_width: f32,
}

impl CoverGrid {
    pub fn new(source: impl GridSource, cx: &UiCx) -> Self {
        let name = source.name().to_owned();
        Self {
            ui: cx.clone(),
            source: Rc::new(source),
            name,
            tile_width: DEFAULT_TILE,
        }
    }

    /// The starting tile width, before a saved size is read. Clamped to 140 to 260 px.
    pub fn tile_width(mut self, width: Pixels) -> Self {
        self.tile_width = width.as_f32().clamp(140.0, 260.0);
        self
    }
}

impl RenderOnce for CoverGrid {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = self.ui;
        let source = self.source;
        let name = self.name;
        let tile_width = self.tile_width;
        let key: ElementId = format!("cover-grid:{name}").into();
        let state = window.use_keyed_state::<GridState>(key, cx, move |window, cx| {
            GridState::new(ui, source, name, tile_width, window, cx)
        });
        div().size_full().child(state)
    }
}
