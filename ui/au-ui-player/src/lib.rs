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
use gpui_kit::FontFeatures;
use std::sync::{Arc, LazyLock};

fn format_time(ms: u32) -> String {
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn tabular() -> FontFeatures {
    static TABULAR: LazyLock<FontFeatures> = LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
    TABULAR.clone()
}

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
