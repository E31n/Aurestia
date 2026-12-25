//! The window and its title bar.

mod notices;
mod place;
mod requests;
mod shell;
mod splash;
mod water;

use au_ui_kit::Registry;

pub use self::place::{DEFAULT_SIZE, window_options};
pub use self::shell::Shell;
pub(crate) use self::splash::mark;
pub use self::splash::{Pour, Splash, logo};
pub use self::water::Water;

pub fn register(_: &mut Registry) {}
