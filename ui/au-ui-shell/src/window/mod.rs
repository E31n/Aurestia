//! The window and its title bar.

mod notices;
mod place;
mod requests;
mod shell;

use au_ui_kit::Registry;

pub use self::place::{DEFAULT_SIZE, window_options};
pub use self::shell::Shell;

pub fn register(_: &mut Registry) {}
