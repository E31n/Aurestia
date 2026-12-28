//! Borderless song info and active synced lyric overlays over the visualiser stage.

use au_contracts::lyrics::{Cursor, LyricLine, SyncLevel};
use au_lyrics::timing::Timing;
use au_ui_kit::motion::{Category, Preset, Reveal};
use au_ui_kit::sung_line::{SungLook, fitted_line, longest_line_em};
use au_ui_kit::{Tokens, UiCx};
use gpui_kit::{
    AnyElement, AvailableSpace, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, TestSupportExt as _, div, linear_color_stop, linear_gradient, px, size, text,
};

use crate::nerds;

/// Soft top fade so fullscreen song details stay legible over bright artwork or strokes.
pub(super) fn top_scrim(tokens: &Tokens) -> AnyElement {
    let shade = linear_gradient(
        180.0,
        linear_color_stop(tokens.background.opacity(0.72), 0.0),
        linear_color_stop(tokens.background.opacity(0.0), 1.0),
    );
    div()
        .id("visualizer-top-scrim")
        .test_support()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(188.0))
        .bg(shade)
        .into_any_element()
}

/// Soft bottom fade so overlay text stays legible over bright artwork without boxes or borders.
pub(super) fn bottom_scrim(tokens: &Tokens) -> AnyElement {
    let shade = linear_gradient(
        180.0,
        linear_color_stop(tokens.background.opacity(0.0), 0.0),
        linear_color_stop(tokens.background.opacity(0.72), 1.0),
    );
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(220.0))
        .bg(shade)
        .into_any_element()
}

/// Format these strings on track or quality changes, outside the spectrum's paint loop.
pub(super) struct Details {
    title: SharedString,
    subtitle: SharedString,
    quality: SharedString,
    cover: Option<au_contracts::ids::CoverId>,
}

impl Details {
    pub fn read(ui: &UiCx) -> Option<Self> {
        let playback = ui.engine.slices().playback.borrow();
        let track = playback.track.as_ref()?;
        let mut facts = nerds::Facts::of(&playback, track, playback.position_ms);
        // Buffer countdown changes continuously. Only the recording's details belong here.
        facts.buffer_ms = None;
        let mut quality = nerds::line(&facts);
        if playback.duration_ms > 0 {
            if !quality.is_empty() {
                quality.push_str("   ·   ");
            }
            quality.push_str(&crate::format_time(playback.duration_ms));
        }
        let mut subtitle = track
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(album) = &track.album
            && !album.title.is_empty()
        {
            if !subtitle.is_empty() {
                subtitle.push_str("  ·  ");
            }
            subtitle.push_str(&album.title);
        }
        Some(Self {
            title: track.title.clone().into(),
            subtitle: subtitle.into(),
            quality: quality.into(),
            cover: track.cover,
        })
    }

    pub fn draw(&self, tokens: &Tokens, layout: &super::stage::Layout, travel: f32) -> AnyElement {
        let scale = layout.scale;
        let margin = px(14.0 + 20.0 * scale);
        let side = px(56.0 + 42.0 * scale);
        let radius = px(9.0 + 5.0 * scale);
        let mut column = div()
            .id("visualizer-info")
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(3.0 + scale))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(20.0 + 14.0 * scale))
                    .line_height(px(25.0 + 16.0 * scale))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.ink)
                    .child(text!(self.title.clone())),
            );
        if !self.subtitle.is_empty() {
            column = column.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(13.0 + 4.0 * scale))
                    .line_height(px(17.0 + 5.0 * scale))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.ink.opacity(0.88))
                    .child(text!(self.subtitle.clone())),
            );
        }
        if !self.quality.is_empty() {
            column = column.child(
                div()
                    .w_full()
                    .truncate()
                    .pt(px(2.0 + 3.0 * scale))
                    .text_size(px(11.0 + 3.5 * scale))
                    .line_height(px(15.0 + 5.0 * scale))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink.opacity(0.82))
                    .child(text!(self.quality.clone())),
            );
        }
        let art = self.cover.map(|id| {
            div()
                .id("visualizer-album-art")
                .test_support()
                .relative()
                .size(side)
                .flex_shrink_0()
                .rounded(radius)
                .shadow(super::controls::pill_shadow(tokens))
                .child(au_ui_kit::cover::cover(Some(id), side).round(radius))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(radius)
                        .border_1()
                        .border_color(tokens.ink.opacity(0.12)),
                )
        });
        div()
            .absolute()
            .top(px(12.0 + 12.0 * scale + 7.0 * travel))
            .left(margin)
            .right(margin)
            .flex()
            .items_start()
            .gap(px(14.0))
            .opacity(1.0 - travel * 0.68)
            .child(column)
            .children(art)
            .into_any_element()
    }
}

/// True when the current track has synced lyrics loaded.
pub(super) fn has_synced_lyrics(ui: &UiCx) -> bool {
    let slices = ui.engine.slices();
    let lyrics = slices.lyrics.borrow();
    let Some(doc) = &lyrics.doc else {
        return false;
    };
    if doc.sync == SyncLevel::None || doc.lines.is_empty() {
        return false;
    }
    let playback = slices.playback.borrow();
    lyrics.track == playback.track.as_ref().map(|t| t.id)
}

#[derive(Default)]
pub(super) struct LyricWidth {
    doc: std::sync::Weak<au_contracts::lyrics::LyricsDoc>,
    em: f32,
    line: Option<u32>,
    reveal: Reveal,
    fit: Option<(f32, f32, bool, SungLook)>,
}

impl LyricWidth {
    // Measure the same wrapped rows that will be painted, only once per line
    // and geometry. Keep the normal row spacing even on short windows.
    fn fit_line(
        &mut self,
        line: &LyricLine,
        mut look: SungLook,
        width: f32,
        height: f32,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) -> SungLook {
        let romanized = look.romanized;
        if let Some((w, h, roman, saved)) = self.fit
            && (w, h, roman) == (width, height, romanized)
        {
            return SungLook {
                active: look.active,
                idle: look.idle,
                ..saved
            };
        }
        let available = size(AvailableSpace::Definite(px(width.max(1.0))), AvailableSpace::MaxContent);
        let mut measure = |look: &SungLook| {
            fitted_line(line, Cursor::default(), look, self.em)
                .layout_as_root(available, window, cx)
                .height
                .as_f32()
        };
        let tall = measure(&look);
        if tall > height {
            look.size = px((look.size.as_f32() * height / tall).max(14.0));
            if look.romanized && measure(&look) > height {
                look.romanized = false;
            }
            if measure(&look) > height {
                look.translation = false;
                if measure(&look) > height {
                    look.reading = false;
                    look.max_lines = Some(if height >= 38.0 { 2 } else { 1 });
                    look.size = px(14.0);
                }
            }
        }
        self.fit = Some((width, height, romanized, look));
        look
    }
}

/// Active synced lyric line centred above the control pill, with reading or translation if present.
/// Returns `None` when there are no synced lyrics or no active line at the current position.
pub(super) fn lyric(
    ui: &UiCx,
    layout: &super::stage::Layout,
    tokens: &Tokens,
    metrics: &mut LyricWidth,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> Option<AnyElement> {
    let slices = ui.engine.slices();
    let lyrics = slices.lyrics.borrow();
    let doc = lyrics.doc.as_ref()?;
    if doc.sync == SyncLevel::None {
        return None;
    }
    let playback = slices.playback.borrow();
    if lyrics.track != playback.track.as_ref().map(|t| t.id) {
        return None;
    }
    let at = playback.position_at(ui.engine.mono_ms());
    let now = Timing::new(doc.clone(), lyrics.offset_ms).at(at);
    let line = doc.lines.get(now.line? as usize)?;
    if line.end_ms > line.start_ms && i64::from(at) + i64::from(lyrics.offset_ms) >= i64::from(line.end_ms) {
        return None;
    }
    let weak = std::sync::Arc::downgrade(doc);
    let changed = !metrics.doc.ptr_eq(&weak);
    if changed {
        metrics.doc = weak;
        metrics.em = longest_line_em(&doc.lines, window);
    }
    if changed || metrics.line != now.line {
        metrics.line = now.line;
        metrics.fit = None;
        metrics.reveal.advance();
    }
    let motion = Category::Visualizer.enabled(cx) && Category::Lyrics.enabled(cx);
    let travel = metrics
        .reveal
        .remaining("visualizer-line", Preset::Snappy, motion, window, cx);
    if motion
        && now.word.is_some()
        && now.word_progress < 1.0
        && playback.status == au_contracts::engine::PlayStatus::Playing
        && window.is_visible()
    {
        window.request_animation_frame();
    }
    let look = SungLook {
        size: px(18.0 + 12.0 * layout.scale),
        active: tokens.lyric_active,
        idle: tokens.lyric_idle,
        reading: true,
        romanized: lyrics.layers.romanized,
        translation: true,
        max_lines: Some(2),
    };
    let padding = 16.0 + 12.0 * layout.scale;
    let travel_px = (layout.lyric_height - 20.0).clamp(0.0, 12.0) * 0.5;
    let look = metrics.fit_line(
        line,
        look,
        layout.width - 2.0 * padding,
        layout.lyric_height - 2.0 * travel_px,
        window,
        cx,
    );

    Some(
        div()
            .id("visualizer-lyric")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px(px(padding))
            .opacity(1.0 - 0.60 * travel)
            .relative()
            .top(px(travel_px * travel))
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_center()
                    .child(fitted_line(line, now, &look, metrics.em)),
            )
            .into_any_element(),
    )
}
