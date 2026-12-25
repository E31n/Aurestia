//! Choosing a version of a song.

mod sheet;

use au_ui_kit::Registry;

pub use self::sheet::{VersionSheet, version_sheet};

pub fn register(_: &mut Registry) {}
