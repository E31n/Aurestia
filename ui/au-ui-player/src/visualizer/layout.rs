//! Visualizer geometry depends on the viewport and enabled layers, never
//! on the currently displayed line or whether playback controls are idle.
use gpui_kit::{Pixels, Size};

use super::Prefs;

pub(super) struct Layout {
    pub scale: f32,
    pub(super) with_bar: bool,
    pub(super) top: f32,
    pub(super) bottom: f32,
    pub(super) controls: f32,
    pub lyric_height: f32,
    pub(super) pill_width: f32,
    pub(super) pill_height: f32,
    pub(super) tools_bottom: f32,
    pub(super) margin: f32,
    pub(super) tools_offset: f32,
    pub(super) watermark_bottom: f32,
    pub layers: au_contracts::lyrics::LyricLayers,
    pub rows: au_ui_kit::sung_line::LayerMetrics,
}

impl Layout {
    pub(super) fn new(
        area: Size<Pixels>,
        full: bool,
        prefs: &Prefs,
        layers: au_contracts::lyrics::LyricLayers,
        with_bar: bool,
        text_scale: f32,
    ) -> Self {
        let width = area.width.as_f32();
        let height = area.height.as_f32();
        let scale = ((width - 480.0) / 920.0).min((height - 360.0) / 450.0).clamp(0.0, 1.0);
        let short = height < 360.0;
        let margin = if height < 440.0 { 6.0 } else { 16.0 };
        let pill_height = if short { 42.0 } else { 50.0 };
        let spacing = pill_height + if short { 4.0 } else { 8.0 };
        // Center playback independently of the visualizer tools. Only put the
        // tools beside it when they fit completely in the right-hand gutter.
        let pill_width = (width * 0.96).min(420.0);
        let beside = full && width >= 3.0 * pill_width + 2.0 * (margin + 12.0);
        let tools_offset = if beside { 2.0 * (pill_width + 12.0) } else { 0.0 };
        let tools_bottom = margin + if full && !beside { spacing } else { 0.0 };
        let controls = tools_bottom + spacing;
        let top = if !prefs.info {
            16.
        } else if with_bar {
            28. + 12. * scale + (15. + 5. * scale) * text_scale
        } else {
            // Cover art stays fixed. Only the three lines of text grow.
            88. + 48. * scale + (57. + 26. * scale) * (text_scale - 1.).max(0.)
        };
        let lyric_size = 18.0 + 16.0 * scale;
        // Keep the normal drawing baseline. Only the enabled layers reserve
        // space, even before a lyric document arrives or during an interlude.
        let available = (height - top - controls - 36.).max(0.);
        // Reserve the ruby band independently. Never shrink the primary line
        // down to the size of its romanization to make room for readings.
        let metrics = |size: f32| {
            let main = size * if layers.reading { 2.10 } else { 1.35 };
            let secondary = size * 0.71;
            let gap = 4.;
            au_ui_kit::sung_line::LayerMetrics {
                main,
                secondary,
                gap,
                secondary_font: size * 0.52,
                height: main + f32::from(u8::from(layers.romanized) + u8::from(layers.translation)) * (secondary + gap),
            }
        };
        let mut rows = metrics(lyric_size);
        if rows.height + 12. > available {
            let gaps = rows.gap * f32::from(u8::from(layers.romanized) + u8::from(layers.translation));
            let ratio = ((available - 12. - gaps) / (rows.height - gaps)).clamp(0., 1.);
            rows = metrics((lyric_size * ratio).max(10.));
        }
        let lyric_height = if prefs.lyrics {
            (rows.height.ceil() + 12.).min(available)
        } else {
            0.
        };
        // Keep the footer clear when the controls fade to the idle watermark.
        // The extra tools row can overlay the art when there are no lyrics.
        let mark_above = full && prefs.keep_playback && (width - pill_width) * 0.5 < 196.;
        let watermark_bottom = margin + if mark_above { pill_height + 12. } else { 10. };
        let footer = if prefs.watermark {
            (margin + spacing).max(watermark_bottom + 24. + 6. * scale + 10.)
        } else {
            margin + spacing
        };
        let bottom = if prefs.lyrics { controls + lyric_height } else { footer };
        let top = top.min((height - bottom - 24.).max(0.));
        Self {
            scale,
            with_bar,
            top,
            bottom,
            controls,
            lyric_height,
            pill_width,
            pill_height,
            tools_bottom,
            margin,
            tools_offset,
            watermark_bottom,
            layers,
            rows,
        }
    }
}
