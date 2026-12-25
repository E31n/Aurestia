//! The player strip at the bottom.

mod commands;
mod layout;
mod parts;
mod render;
mod state;

pub use self::state::PlayerBar;

pub fn register(reg: &mut au_ui_kit::Registry) {
    commands::register(reg);
}
