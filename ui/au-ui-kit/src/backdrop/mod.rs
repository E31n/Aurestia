//! One shared blurred cover for the whole window: behind pages (`veil`) and aligned behind sheets (`frosted`).

mod draw;
mod process;
mod stage;
mod store;

use crate::registry::Registry;

pub use self::draw::{FrostLevel, Frosted, Veil, frosted, veil};
pub use self::process::{OUT_SIDE, WORK_SIDE, contrast_ratio, process_pixels, relative_luminance, worst_contrast};
pub use self::store::{
    blur_count, current, drain_retired, release, set_blur, set_image, set_image_rgba, sync, visualizer_colors,
};
pub use au_theme::palette::visualizer::ColorStyle;

pub const BLUR_SETTING: &str = "backdrop.blur";
pub const DEFAULT_BLUR: u8 = 67;

pub fn blur_percent(settings: &au_contracts::engine::SettingsSlice) -> u8 {
    settings
        .ui::<u8>(BLUR_SETTING)
        .filter(|&value| value <= 100)
        .unwrap_or(DEFAULT_BLUR)
}

pub fn register(_: &mut Registry) {}
