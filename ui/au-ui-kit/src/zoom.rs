use gpui_kit::{App, Global};

/// The zoom the window is drawn in at this moment, set by the app that owns the window. The setting changes a frame
/// earlier, and whoever followed that would lay everything out twice.
#[derive(Clone, Copy)]
pub struct Zoomed(pub f32);

impl Global for Zoomed {}

impl Zoomed {
    pub fn now(cx: &App) -> f32 {
        cx.try_global::<Self>().map_or(1.0, |zoomed| zoomed.0)
    }
}
