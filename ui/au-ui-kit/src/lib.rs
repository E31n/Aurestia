//! What all screens share: colours, controls, covers, lists, motion, strings.
//!
//! How to write a screen with it: `ui/README.md`.

// The long list of colours in `theme.rs` needs more than the usual 128.
#![recursion_limit = "256"]

pub mod backdrop;
pub mod clip;
pub mod controls;
pub mod cover;
mod curtain;
pub mod drawing;
mod follow;
pub mod grid;
mod icons;
pub mod loading;
pub mod motion;
mod nav;
pub mod optional;
pub mod pagination;
mod picture;
pub mod player_keys;
mod playhead;
pub mod playlist;
mod registry;
pub mod strings;
pub mod sung_line;
#[cfg(all(feature = "testing", not(target_family = "wasm")))]
pub mod testing;
mod theme;
pub mod top_field;
pub mod track_list;
pub mod video;
pub mod visualizer;
mod zoom;

use std::borrow::Cow;

use gpui_kit::App;

pub use self::curtain::{cover_windows, windows_covered};
pub use self::follow::{follow, follow_when};
pub use self::icons::{Assets, IconName};
pub use self::nav::{History, LONGEST, Nav, home};
pub use self::picture::{packed_picture, picture, shrink, small_picture};

pub use self::playhead::Playhead;
pub use self::registry::{Command, Control, Refused, Registry, SettingRow, SettingsPage, UiCx, ViewFactory};
pub use self::theme::{
    BLEND, FONT, GRADIENT_SETTING, Tokens, colour, font_family, set_gradient, set_theme, set_theme_paused, set_ui_font,
};
pub use self::zoom::Zoomed;

/// Release idle artwork after the last visible main-window frame is gone.
/// Each cache preserves resources still needed by the mini player.
pub fn trim_idle_images(cx: &mut App) {
    cover::trim_idle(cx);
    drawing::trim_idle(cx);
    #[cfg(not(target_family = "wasm"))]
    picture::trim_idle(cx);
}

/// The baseline for interface type and line heights, in logical pixels.
pub const ROOT_FONT_SIZE: u8 = 14;

/// Keep the type hierarchy proportional to the user's root size without scaling window geometry.
pub fn type_size(design_px: f32) -> gpui_kit::Rems {
    gpui_kit::rems(design_px / f32::from(ROOT_FONT_SIZE))
}

/// Once, before the first window: controls, fonts and the first colours.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    let font = Cow::Borrowed(include_bytes!("../fonts/InterVariable.ttf").as_slice());
    if let Err(error) = cx.text_system().add_fonts(vec![font]) {
        tracing::error!(%error, "the font of the app cannot be used");
    }
    theme::find_font(cx);
    theme::init(cx);
}

pub fn register(reg: &mut Registry) {
    backdrop::register(reg);
    clip::register(reg);
    cover::register(reg);
    grid::register(reg);
    sung_line::register(reg);
    track_list::register(reg);
    video::register(reg);
    visualizer::register(reg);
}
