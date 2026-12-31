//! The player strip at the bottom.

mod commands;
mod layout;
mod parts;
mod render;
mod sleep;
mod state;

pub(crate) use self::parts::format_time;
pub(crate) use self::state::PlacementChanged;
pub use self::state::PlayerBar;

pub fn register(reg: &mut au_ui_kit::Registry) {
    commands::register(reg);
}

pub(crate) fn set_volume(ui: &au_ui_kit::UiCx, value: f32) {
    use au_contracts::engine::{Intent, PlaybackIntent};
    let muted = ui.engine.slices().playback.borrow().dsp.muted;
    ui.engine
        .dispatch(Intent::Playback(PlaybackIntent::SetVolume { value }));
    if muted {
        ui.engine
            .dispatch(Intent::Playback(PlaybackIntent::SetMuted { on: false }));
    }
}
