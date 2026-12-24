//! Sizes, text measuring and the two curves of the Now Playing page.

use au_ui_kit::motion::{Preset, spring};
use gpui_kit::{Context, FontWeight, Pixels, TextRun, Window, px};

use super::NowPlaying;
use super::layout::Layout;

/// The size of the title in a layout, 32 to 40 px.
pub(super) fn title_px(layout: Layout, has_slot: bool, phone: bool) -> f32 {
    if phone {
        32.0
    } else {
        match layout {
            Layout::Poster => 40.0,
            Layout::Lyrics | Layout::Queue if has_slot => 32.0,
            _ => 36.0,
        }
    }
}

/// How wide the text and the seek bar may be in a layout.
pub(super) fn column_px(layout: Layout, has_slot: bool, phone: bool, width: f32) -> f32 {
    let pad = if phone { 20.0 } else { 48.0 };
    let content = (width - 2.0 * pad).max(0.0);
    if phone {
        content
    } else {
        match layout {
            Layout::Lyrics | Layout::Queue if has_slot => 360.0_f32.min(content),
            _ => 560.0_f32.min(content),
        }
    }
}

/// The width the title takes when it is drawn at `size` px.
pub(super) fn measure_title(window: &Window, title: &str, size: f32) -> Pixels {
    if title.is_empty() {
        return px(0.0);
    }
    let font = gpui_kit::Font {
        weight: FontWeight::SEMIBOLD,
        ..gpui_kit::font(au_ui_kit::FONT)
    };
    let run = TextRun {
        len: title.len(),
        font,
        ..TextRun::default()
    };
    window
        .text_system()
        .layout_line(title.to_owned(), px(size), &[run], None)
        .width
}

/// How far the cover slides in and how much the text has faded in after a song change: both 0 to 1.
///
/// The spring rolls toward 1 and back to 0 on every new `play`, so each new song arrives from the same side at once.
pub(super) fn song_reveal(play: u64, window: &mut Window, cx: &mut Context<NowPlaying>) -> (f32, f32) {
    let odd = (play & 1) == 1;
    let target = if odd { 1.0 } else { 0.0 };
    let value = spring("now-playing-song", target, Preset::Smooth, window, cx);
    if odd {
        (1.0 - value, value)
    } else {
        (value, 1.0 - value)
    }
}

/// A long title pauses, glides to its end, pauses and glides back.
pub(super) fn marquee_ease(phase: f32) -> f32 {
    let phase = phase.clamp(0.0, 1.0);
    const HOLD: f32 = 0.12;
    let moving = 1.0 - 2.0 * HOLD;
    let half = moving * 0.5;
    if phase < HOLD {
        0.0
    } else if phase < HOLD + half {
        ease((phase - HOLD) / half)
    } else if phase < HOLD + moving {
        1.0 - ease((phase - HOLD - half) / half)
    } else {
        0.0
    }
}

fn ease(share: f32) -> f32 {
    share * share * (3.0 - 2.0 * share)
}
