//! Window, navigation, player bar, palette, settings.

pub mod connect;
pub mod keymap;
pub mod mini;
pub mod nav;
pub mod onboarding;
pub mod palette;
pub mod player_bar;
pub mod settings;
pub mod sources;
pub mod window;

use au_ui_kit::Registry;

/// Tells the app what is in this crate. A new screen fills the `register` of its own module.
pub fn register(reg: &mut Registry) {
    connect::register(reg);
    keymap::register(reg);
    mini::register(reg);
    nav::register(reg);
    onboarding::register(reg);
    palette::register(reg);
    player_bar::register(reg);
    settings::register(reg);
    sources::register(reg);
    window::register(reg);
}
