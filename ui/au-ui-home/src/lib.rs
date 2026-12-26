//! The lobby and the widget builder.

mod area;
pub mod blocks;
pub mod builder;
mod card;
pub mod customise;
mod decor;
pub mod editor;
mod material;
pub mod pickers;
pub mod scene;
#[cfg(not(target_family = "wasm"))]
mod spine;
mod stage;
mod tile;
pub mod tile_settings;

use au_ui_kit::Registry;

pub use area::{Hit, StageArea, TileArea};
pub use decor::Tempo;
pub use tile::TileBody;

pub fn register(reg: &mut Registry) {
    stage::register(reg);
    blocks::register(reg);
    builder::register(reg);
    customise::register(reg);
    editor::register(reg);
    pickers::register(reg);
    scene::register(reg);
    tile_settings::register(reg);
}
