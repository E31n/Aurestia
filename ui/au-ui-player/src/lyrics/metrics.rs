//! Pure timing, layout, opacity, blur-tier and label helpers for the lyrics view.

use au_contracts::engine::SettingsSlice;
use au_contracts::lyrics::{Cursor, LyricsChoice, LyricsDoc, LyricsOrigin, SyncLevel, Voice};
use au_lyrics::timing::Timing;

/// Which layers a document actually contains, so the menu only offers relevant switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AvailableLayers {
    pub reading: bool,
    pub romanized: bool,
    pub translation: bool,
}

impl AvailableLayers {
    pub fn of(doc: &LyricsDoc) -> Self {
        Self {
            reading: doc.lines.iter().any(|line| !line.ruby.is_empty()),
            romanized: doc
                .lines
                .iter()
                .any(|line| line.romanized.as_deref().is_some_and(|text| !text.trim().is_empty())),
            translation: doc
                .lines
                .iter()
                .any(|line| line.translation.as_deref().is_some_and(|text| !text.is_empty())),
        }
    }

    pub fn any(self) -> bool {
        self.reading || self.romanized || self.translation
    }
}

/// Strength tier for inactive lines.
///
/// Distance classification only. The lyrics view keeps text sharp at every distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurTier {
    None,
    Soft,
    Strong,
}

/// Inactive blur tier for a line at `distance` from the active line.
pub fn blur_tier(distance: i64, synced: bool, reduce_motion: bool) -> BlurTier {
    if !synced || reduce_motion {
        return BlurTier::None;
    }
    match distance.unsigned_abs() {
        0 => BlurTier::None,
        1 | 2 => BlurTier::Soft,
        _ => BlurTier::Strong,
    }
}

/// The theme already adjusts idle and annotation colours for contrast. Fading the
/// row again would also dim small readings and translations in high contrast.
pub fn line_opacity(_distance: i64, _synced: bool, _has_active: bool) -> f32 {
    1.0
}

/// Move the reading position independently of playback.
pub(super) fn browse_line(key: &str, current: usize, count: usize, page: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let target = match key {
        "up" => current.saturating_sub(1),
        "down" => current.saturating_add(1),
        "pageup" => current.saturating_sub(page.max(1)),
        "pagedown" => current.saturating_add(page.max(1)),
        "home" => 0,
        "end" => last,
        _ => return None,
    };
    Some(target.min(last))
}

/// Base and active line font sizes for the available width and placement.
pub fn font_sizes(width: f32, standalone: bool) -> (f32, f32) {
    if width < 480.0 {
        (20.0, 24.0)
    } else if standalone {
        let base = (width * 0.027).clamp(26.0, 44.0);
        (base, (base * 1.14).round())
    } else {
        let base = (width * 0.04).clamp(22.0, 30.0);
        (base, (base * 1.14).round())
    }
}

pub(super) const SIZE_PERCENT: [u8; 4] = [85, 100, 120, 145];

pub(super) fn size_percent(settings: &SettingsSlice) -> u8 {
    settings
        .ui::<u8>("lyrics-size")
        .filter(|value| SIZE_PERCENT.contains(value))
        .unwrap_or(100)
}

/// Keep the responsive size and legacy presets until a specific root scale is chosen.
pub fn scaled_font_sizes(width: f32, standalone: bool, settings: &SettingsSlice) -> (f32, f32) {
    let style = super::typography::Typography::read(settings);
    style.sizes(super::typography::Layer::Original, width, standalone)
}

/// Adjusts a line's font size for secondary / background voices.
pub fn voice_font_size(size: f32, voice: Voice) -> f32 {
    match voice {
        Voice::Background => (size * 0.78).round().max(13.0).min(size),
        _ => size,
    }
}

/// Vertical spacing between lyric lines.
pub fn line_gap(standalone: bool, width: f32) -> f32 {
    if width < 480.0 {
        16.0
    } else if standalone {
        22.0
    } else {
        16.0
    }
}

/// Horizontal content padding for the lyrics column.
pub fn horizontal_pad(standalone: bool, width: f32) -> f32 {
    if width < 480.0 {
        16.0
    } else if standalone {
        36.0
    } else {
        20.0
    }
}

/// Computes the target vertical scroll offset (<= 0) so the active line's center sits at 40% of the viewport height.
pub fn active_anchor_y(
    container_top: f32,
    container_height: f32,
    line_top: f32,
    line_height: f32,
    max_offset: f32,
) -> f32 {
    let desired_center = container_top + container_height * 0.40;
    let line_center = line_top + line_height * 0.5;
    let raw = desired_center - line_center;
    let limit = max_offset.max(0.0);
    raw.clamp(-limit, 0.0)
}

/// Formats `offset_ms` as seconds with one decimal place, matching the 0.1 s menu steps.
pub fn format_offset_s(offset_ms: i32) -> String {
    if offset_ms == 0 {
        return "0.0 s".to_owned();
    }
    let tenths = offset_ms as f64 / 1000.0;
    if offset_ms > 0 {
        format!("+{tenths:.1} s")
    } else {
        format!("\u{2212}{:.1} s", tenths.abs())
    }
}

/// String key describing where a lyrics document came from.
pub fn origin_label_key(origin: &LyricsOrigin) -> &'static str {
    match origin {
        LyricsOrigin::Embedded => "lyrics.origin-embedded",
        LyricsOrigin::Sidecar => "lyrics.origin-sidecar",
        LyricsOrigin::Server { .. } => "lyrics.origin-server",
        LyricsOrigin::Lrclib => "lyrics.origin-lrclib",
        LyricsOrigin::User => "lyrics.origin-user",
        _ => "lyrics.origin-other",
    }
}

/// String key describing a document's sync precision.
pub fn sync_label_key(sync: SyncLevel) -> &'static str {
    match sync {
        SyncLevel::Word => "lyrics.sync-word",
        SyncLevel::Line => "lyrics.sync-line",
        _ => "lyrics.sync-none",
    }
}

/// Best-matching choice key for the currently shown document, since `LyricsSlice` has no `active_key` field.
pub fn active_choice_key<'a>(doc: &LyricsDoc, choices: &'a [LyricsChoice]) -> Option<&'a str> {
    choices
        .iter()
        .find(|choice| choice.origin == doc.origin && choice.sync == doc.sync && choice.lang == doc.lang)
        .or_else(|| {
            choices
                .iter()
                .find(|choice| choice.origin == doc.origin && choice.sync == doc.sync)
        })
        .map(|choice| choice.key.as_str())
}

/// How many milliseconds to wait before drawing the next playing frame.
///
/// Word sync draws smoothly (~60 fps) only while actively inside a word that has a positive
/// duration; between words and during line-synced playback it sleeps until `Timing::next_change`.
pub fn frame_wait_ms(
    doc: &LyricsDoc,
    timing: &Timing,
    position_ms: u32,
    offset_ms: i32,
    cursor: Cursor,
    speed: f64,
) -> Option<u64> {
    if doc.sync == SyncLevel::None || speed <= 0.0 || !speed.is_finite() {
        return None;
    }
    let next_change = timing.next_change(position_ms).map(|at| at.saturating_sub(position_ms));
    if doc.sync == SyncLevel::Word
        && let (Some(line_idx), Some(word_idx)) = (cursor.line, cursor.word)
        && let Some(line) = doc.lines.get(line_idx as usize)
        && let Some(word) = line.words.get(word_idx as usize)
        && word.end_ms > word.start_ms
    {
        let shifted = i64::from(position_ms) + i64::from(offset_ms);
        if shifted < i64::from(word.end_ms) {
            let until_word_end = (i64::from(word.end_ms) - shifted).max(1) as u64;
            let raw_wait = next_change
                .map_or(16, |ms| u64::from(ms).clamp(1, 16))
                .min(until_word_end);
            return Some(((raw_wait as f64) / speed).ceil().max(1.0) as u64);
        }
    }
    let delta = next_change?;
    Some(((f64::from(delta).max(1.0)) / speed).ceil().max(1.0) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upcoming_lyrics_keep_the_theme_contrast() {
        for distance in [0, 1, 2, 10] {
            assert_eq!(line_opacity(distance, true, true), 1.0);
        }
        assert_eq!(line_opacity(0, true, false), 1.0);
    }

    #[test]
    fn browsing_stays_in_the_document_and_leaves_activation_to_the_row() {
        for row in 3..13 {
            assert_eq!(browse_line("down", row, 15, 4), Some(row + 1));
        }
        let row = 13;
        assert_eq!(browse_line("pagedown", row, 15, 4), Some(14));
        assert_eq!(browse_line("pageup", row, 15, 4), Some(9));
        assert_eq!(browse_line("up", 0, 15, 4), Some(0));
        assert_eq!(browse_line("end", row, 15, 4), Some(14));
        assert_eq!(browse_line("home", row, 15, 4), Some(0));
        assert_eq!(browse_line("enter", row, 15, 4), None);
        assert_eq!(browse_line("space", row, 15, 4), None);
        assert_eq!(browse_line("down", 0, 0, 0), None);
    }
}
