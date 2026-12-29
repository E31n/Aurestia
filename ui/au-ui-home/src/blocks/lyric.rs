use au_contracts::lyrics::Cursor;
use au_lyrics::timing::Timing;
use au_ui_kit::sung_line::{SungLook, sung_line};
use gpui_kit::{Div, Hsla, ParentElement as _, Styled as _, div};

use super::render::Part;

impl Part {
    pub fn lyric(&self, lines: u8, translation: bool, active: Hsla) -> Div {
        let base = div().size_full().flex().flex_col().justify_center().overflow_hidden();
        let slices = self.ui.engine.slices();
        let lyrics = slices.lyrics.borrow();
        let Some(doc) = &lyrics.doc else { return base };
        let playback = slices.playback.borrow();
        if lyrics.track != playback.track.as_ref().map(|t| t.id) {
            return base;
        }
        let at = playback.position_at(self.ui.engine.mono_ms());
        let now = Timing::new(doc.clone(), lyrics.offset_ms).at(at);
        let count = usize::from(lines.clamp(1, 5));
        let center = now.line.unwrap_or_default() as usize;
        let start = center
            .saturating_sub(count / 2)
            .min(doc.lines.len().saturating_sub(count));
        let look = SungLook {
            size: self.data.style.px(1.65 * self.data.style.look.text_scale),
            active,
            idle: self.data.style.tokens.lyric_idle,
            reading: lyrics.layers.reading,
            romanized: lyrics.layers.romanized,
            translation,
            bold: false,
            italic: false,
            max_lines: Some(1),
        };
        base.children(
            doc.lines
                .iter()
                .enumerate()
                .skip(start)
                .take(count)
                .map(|(index, line)| {
                    let cursor = if index == center { now } else { Cursor::default() };
                    sung_line(line, cursor, &look)
                }),
        )
    }
}
