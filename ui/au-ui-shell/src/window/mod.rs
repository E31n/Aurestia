//! The window and its title bar.

mod frame;
mod notices;
mod place;
mod rail;
mod requests;
mod shell;
mod splash;
mod title_bar;
mod water;

use au_ui_kit::Registry;

pub use self::frame::{Zoomed, zoom};
pub use self::place::{DEFAULT_SIZE, window_options};
pub use self::shell::Shell;
pub(crate) use self::splash::mark;
pub use self::splash::{Pour, Splash, logo};
pub use self::water::Water;

pub fn register(reg: &mut Registry) {
    frame::register(reg);
}
