//! Now playing, queue, lyrics, visualisers, sound.

pub mod ambient;
pub mod bookmarks;
pub mod lyrics;
pub mod nerds;
pub mod now_playing;
pub mod practice;
pub mod queue;
pub mod sound;
pub mod visualizer;

use au_ui_kit::Registry;

/// Tells the app what is in this crate. A new screen fills the `register` of its own module.
pub fn register(reg: &mut Registry) {
    ambient::register(reg);
    bookmarks::register(reg);
    lyrics::register(reg);
    nerds::register(reg);
    now_playing::register(reg);
    practice::register(reg);
    queue::register(reg);
    sound::register(reg);
    visualizer::register(reg);
}
