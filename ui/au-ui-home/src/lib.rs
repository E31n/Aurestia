//! The lobby and the widget builder.

pub mod blocks;
pub mod builder;
pub mod customise;
pub mod editor;
pub mod pickers;
pub mod scene;
pub mod tile_settings;

use au_ui_kit::Registry;

/// Tells the app what is in this crate. A new screen fills the `register` of its own module.
pub fn register(reg: &mut Registry) {
    blocks::register(reg);
    builder::register(reg);
    customise::register(reg);
    editor::register(reg);
    pickers::register(reg);
    scene::register(reg);
    tile_settings::register(reg);
}
