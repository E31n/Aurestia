//! Sizes, text measuring and animation curves for the calm Now Playing page.

use au_ui_kit::motion::{Preset, spring};
use gpui_kit::{Context, FontWeight, Pixels, TextRun, Window, px};

use super::NowPlaying;

/// Cover art size: the approved mockup's at 1280 by 800, and larger in a larger window.
pub(super) fn cover_px(split: bool, small: bool, phone: bool, width: f32, height: f32) -> f32 {
    if phone {
        let avail = (width - 40.0).min(height * 0.42);
        return if small {
            avail.clamp(140.0, 240.0)
        } else {
            avail.clamp(160.0, 340.0)
        };
    }
    if split {
        if small {
            (height * 0.275).min(width * 0.20).clamp(150.0, 320.0)
        } else {
            (height * 0.37).min(width * 0.23).clamp(180.0, 440.0)
        }
    } else if small {
        (height * 0.375).min(width * 0.28).clamp(180.0, 420.0)
    } else {
        (height * 0.55).min(width * 0.38).clamp(240.0, 640.0)
    }
}

/// The size of the track title.
pub(super) fn title_px(split: bool, phone: bool, width: f32) -> f32 {
    if phone {
        26.0
    } else if split {
        (width * 0.022).clamp(22.0, 28.0)
    } else {
        (width * 0.0297).clamp(26.0, 46.0)
    }
}

/// How wide the text and controls column sits on each layout.
pub(super) fn controls_width_px(split: bool, phone: bool, width: f32) -> f32 {
    if phone {
        (width - 40.0).max(0.0)
    } else if split {
        (width * 0.36).clamp(280.0, 360.0).max((width * 0.24).min(460.0))
    } else {
        (width * 0.38).clamp(320.0, 420.0).max((width * 0.26).min(520.0))
    }
}

/// The width the title takes when it is drawn at `size` px.
pub(super) fn measure_title(window: &Window, title: &str, size: f32) -> Pixels {
    if title.is_empty() {
        return px(0.0);
    }
    let font = gpui_kit::Font {
        weight: FontWeight::BOLD,
        ..gpui_kit::font(au_ui_kit::font_family())
    };
    let run = TextRun {
        len: title.len(),
        font,
        ..TextRun::default()
    };
    window.text_system().layout_line(title, px(size), &[run], None).width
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

/// Corner radius of the play button: circle when paused, rounded square when playing.
pub(super) fn play_radius(playing: bool, size: f32, window: &mut Window, cx: &mut Context<NowPlaying>) -> f32 {
    let target = if playing {
        (size * 0.29).round()
    } else {
        size * 0.5
    };
    spring("now-playing-play-radius", target, Preset::Smooth, window, cx)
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
