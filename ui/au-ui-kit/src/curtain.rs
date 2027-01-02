use gpui_kit::{App, Global};

/// Whether something still covers the whole window, such as the logo of the startup screen. What plays only once waits
/// behind it.
struct Curtain(bool);

impl Global for Curtain {}

/// Opening it draws every window again, so that whatever waited can begin.
pub fn cover_windows(covered: bool, cx: &mut App) {
    if windows_covered(cx) != covered {
        cx.set_global(Curtain(covered));
        cx.refresh_windows();
    }
}

pub fn windows_covered(cx: &App) -> bool {
    cx.try_global::<Curtain>().is_some_and(|curtain| curtain.0)
}
