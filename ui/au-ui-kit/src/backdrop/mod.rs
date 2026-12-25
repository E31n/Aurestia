//! One shared blurred cover for the whole window: behind pages (`veil`) and aligned behind sheets (`frosted`).

mod draw;
mod process;
mod store;

use crate::registry::Registry;

pub use self::draw::{FrostLevel, Frosted, Veil, frosted, veil};
pub use self::process::{OUT_SIDE, WORK_SIDE, contrast_ratio, process_pixels, relative_luminance, worst_contrast};
pub use self::store::{blur_count, current, drain_retired, set_image, set_image_rgba, sync};

pub fn register(_: &mut Registry) {}
