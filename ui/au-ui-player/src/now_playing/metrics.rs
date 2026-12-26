//! Sizes, text measuring and animation curves for the calm Now Playing page.

use au_ui_kit::motion::{Preset, spring};
use gpui_kit::{Context, FontWeight, Pixels, TextRun, Window, px};

use super::NowPlaying;

pub(super) fn stage_pad(width: f32) -> f32 {
    if width < 800.0 { 16.0 } else { 32.0 }
}

pub(super) fn stage_gap(width: f32) -> f32 {
    (width * 0.04).clamp(16.0, 64.0)
}

/// Keep the controls reachable even in a short window. The stack can scroll below this size.
pub(super) fn cover_px(split: bool, small: bool, phone: bool, width: f32, height: f32) -> f32 {
    let controls = controls_width_px(split, phone, width);
    let size = if phone || split {
        (height - 352.0).max(96.0).min(controls).min(440.0)
    } else {
        let available = width - controls - stage_gap(width) - 2.0 * stage_pad(width);
        available.min(height * 0.68).min(width * 0.42).clamp(60.0, 720.0)
    };
    (size * if small { 0.72 } else { 1.0 }).floor()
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
        (width - 32.0).clamp(0.0, 480.0)
    } else if split {
        (width * 0.36).clamp(280.0, 460.0)
    } else {
        (width * 0.40).clamp(280.0, 620.0)
    }
}

/// Scale measured glyphs together, leaving a little room for rounding at the new size.
pub(super) fn fit_title(size: f32, measured: f32, available: f32) -> (f32, f32) {
    if measured <= available {
        return (size, measured);
    }
    let minimum = (size * 0.72).max(20.0);
    let fitted = (size * (available - 2.0) / measured).floor().max(minimum);
    (fitted, measured * fitted / size)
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
    let target = if playing { (size * 0.29).round() } else { size * 0.5 };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_and_controls_fit_even_beside_an_expanded_sidebar() {
        for width in [500.0, 664.0, 800.0, 1060.0, 1395.0, 1800.0] {
            let cover = cover_px(false, false, false, width, 840.0);
            let controls = controls_width_px(false, false, width);
            assert!(cover + controls + stage_gap(width) + 2.0 * stage_pad(width) <= width + 1.0);
        }
        assert!(controls_width_px(false, false, 1395.0) >= 520.0);
        assert!(cover_px(false, false, false, 1395.0, 840.0) >= 500.0);
    }

    #[test]
    fn titles_shrink_before_they_move() {
        assert_eq!(fit_title(40.0, 300.0, 420.0), (40.0, 300.0));
        let (size, width) = fit_title(40.0, 500.0, 420.0);
        assert!((30.0..40.0).contains(&size));
        assert!(width <= 420.0);
        assert!(fit_title(26.0, 1800.0, 240.0).0 >= 20.0);
    }
}
