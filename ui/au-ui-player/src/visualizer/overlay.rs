//! Borderless song info and active synced lyric overlays over the visualiser stage.

use au_contracts::lyrics::SyncLevel;
use au_lyrics::timing::Timing;
use au_ui_kit::motion::{Category, Preset, Reveal};
use au_ui_kit::sung_line::{SungLook, fitted_line, longest_line_em};
use au_ui_kit::{Tokens, UiCx, type_size};
use gpui_kit::{
    AnyElement, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, SharedString,
    Styled as _, TestSupportExt as _, div, linear_color_stop, linear_gradient, px, text,
};

use crate::nerds;

/// Soft top fade so fullscreen song details stay legible over bright artwork or strokes.
pub(super) fn top_scrim(tokens: &Tokens, radius: Pixels, top: f32) -> AnyElement {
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
        .h(px(top + 52.))
        .max_h_full()
        .rounded(radius)
        .bg(shade)
        .into_any_element()
}

/// Soft bottom fade so overlay text stays legible over bright artwork without boxes or borders.
pub(super) fn bottom_scrim(tokens: &Tokens, radius: Pixels, inset: Pixels) -> AnyElement {
    let shade = linear_gradient(
        180.0,
        linear_color_stop(tokens.background.opacity(0.0), 0.0),
        linear_color_stop(tokens.background.opacity(0.72), 1.0),
    );
    div()
        .id("visualizer-bottom-scrim")
        .test_support()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(220.0) + inset)
        .max_h_full()
        .rounded(radius)
        .bg(shade)
        .into_any_element()
}

/// Format these strings on track or quality changes, outside the spectrum's paint loop.
pub(super) struct Details {
    title: SharedString,
    subtitle: SharedString,
    quality: SharedString,
    album_quality: SharedString,
    cover: Option<au_contracts::ids::CoverId>,
}

impl Details {
    pub fn read(ui: &UiCx) -> Option<Self> {
        let playback = ui.engine.slices().playback.borrow();
        let track = playback.track.as_ref()?;
        let mut facts = nerds::Facts::of(&playback, track, playback.position_ms);
        // Buffer countdown changes continuously. Only the recording's details belong here.
        facts.buffer_ms = None;
        let sources = ui.engine.slices().sources.borrow();
        let server = playback
            .version
            .and_then(|id| track.versions.iter().find(|version| version.id == id))
            .and_then(|version| sources.sources.iter().find(|s| s.config.id == version.source))
            .and_then(|source| match source.config.kind {
                au_contracts::provider::SourceKind::Subsonic => Some("Subsonic"),
                au_contracts::provider::SourceKind::Jellyfin => Some("Jellyfin"),
                _ => None,
            });
        // Data Saver may substitute a different provider while leaving the
        // library version intact. In that case only the generic source is known.
        // A substituted stream stays marked transcoded for the whole play,
        // even if the listener turns Data Saver off before the next track.
        let server = server.filter(|_| !playback.transcoded && facts.local == Some(false));
        if server.is_some() {
            facts.local = None;
        }
        let audio = nerds::line(&facts);
        let album = track.album.as_ref().map(|album| album.title.as_str());
        let duration = (playback.duration_ms > 0).then(|| crate::format_time(playback.duration_ms));
        let artists = track
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let join = |parts: &[Option<&str>]| {
            parts
                .iter()
                .flatten()
                .copied()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("  ·  ")
        };
        let subtitle = join(&[Some(&artists), album]);
        let quality = join(&[Some(&audio), duration.as_deref(), server]);
        // The shell strip already supplies title, artist, cover and duration.
        let album_quality = join(&[album, Some(&audio), server]);
        Some(Self {
            title: track.title.clone().into(),
            subtitle: subtitle.into(),
            quality: quality.into(),
            album_quality: album_quality.into(),
            cover: track.cover,
        })
    }

    pub fn draw(
        &self,
        tokens: &Tokens,
        layout: &super::layout::Layout,
        travel: f32,
        show_art: bool,
        embedded: bool,
    ) -> AnyElement {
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
            .gap(px(3.0 + scale));
        if !layout.with_bar {
            column = column.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(type_size(20.0 + 14.0 * scale))
                    .line_height(type_size(25.0 + 16.0 * scale))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tokens.ink)
                    .child(text!(self.title.clone())),
            );
        }
        if !layout.with_bar && !self.subtitle.is_empty() {
            column = column.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(type_size(13.0 + 4.0 * scale))
                    .line_height(type_size(17.0 + 5.0 * scale))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tokens.accent)
                    .child(text!(self.subtitle.clone())),
            );
        }
        let quality = if layout.with_bar {
            &self.album_quality
        } else {
            &self.quality
        };
        if !quality.is_empty() {
            column = column.child(
                div()
                    .w_full()
                    .truncate()
                    .pt(px(2.0 + 3.0 * scale))
                    .text_size(type_size(11.0 + 3.5 * scale))
                    .line_height(type_size(15.0 + 5.0 * scale))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_muted)
                    .child(text!(quality.clone())),
            );
        }
        let art = self.cover.filter(|_| show_art && !layout.with_bar).map(|id| {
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
            .right(if embedded { px(56.) } else { margin })
            .flex()
            .items_start()
            .gap(px(14.0))
            .opacity(1.0 - travel * 0.68)
            .child(column)
            .children(art)
            .into_any_element()
    }
}

/// The renderer already drives word progress while a word is being sung.
/// A one-shot timer only needs to bridge quiet periods and mark boundaries.
pub(super) fn lyric_wait(ui: &UiCx) -> Option<std::time::Duration> {
    let slices = ui.engine.slices();
    let playback = slices.playback.borrow();
    let speed = f64::from(playback.dsp.speed);
    if playback.status != au_contracts::engine::PlayStatus::Playing || !speed.is_finite() || speed <= 0. {
        return None;
    }
    let lyrics = slices.lyrics.borrow();
    let doc = lyrics.doc.as_ref()?;
    if doc.sync == SyncLevel::None || lyrics.track != Some(playback.track.as_ref()?.id) {
        return None;
    }
    let at = playback.position_at(ui.engine.mono_ms());
    // Position interpolation stops at the last report until the duration is known.
    // Follow those reports without repeatedly scheduling an unreachable boundary.
    if playback.duration_ms == 0 {
        return Some(std::time::Duration::from_millis(250));
    }
    let timing = Timing::new(doc.clone(), lyrics.offset_ms);
    let cursor = timing.at(at);
    let line = cursor.line.and_then(|i| doc.lines.get(i as usize));
    let word = cursor.word.and_then(|i| line?.words.get(i as usize));
    let end = |ms: u32| ms.saturating_add_signed(lyrics.offset_ms.saturating_neg());
    let boundary = [
        timing.next_change(at),
        line.map(|line| end(line.end_ms)),
        word.map(|word| end(word.end_ms)),
        playback.loop_range.as_ref().map(|span| span.end_ms),
    ]
    .into_iter()
    .flatten()
    .filter(|&ms| ms > at && ms <= playback.duration_ms)
    .min()?;
    let wait_ms = (f64::from(boundary - at) / speed).ceil().max(1.);
    Some(std::time::Duration::from_millis(wait_ms as u64))
}

#[derive(Default)]
pub(super) struct LyricWidth {
    doc: std::sync::Weak<au_contracts::lyrics::LyricsDoc>,
    em: f32,
    line: Option<u32>,
    reveal: Reveal,
    has_ruby: bool,
}

/// Active synced lyric line centred above the control pill, with reading or translation if present.
/// Returns `None` when there are no synced lyrics or no active line at the current position.
pub(super) fn lyric(
    ui: &UiCx,
    layout: &super::layout::Layout,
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
        metrics.has_ruby = doc.lines.iter().any(|line| !line.ruby.is_empty());
    }
    if changed || metrics.line != now.line {
        metrics.line = now.line;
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
        au_ui_kit::motion::playback_frame(window, cx);
    }
    let rows = layout.rows;
    let reading = layout.layers.reading && metrics.has_ruby;
    let look = SungLook {
        size: px(rows.main_font(layout.layers.reading)),
        active: tokens.ink,
        idle: tokens.lyric_idle,
        reading,
        romanized: false,
        translation: false,
        bold: true,
        italic: false,
        max_lines: Some(1),
    };
    let padding = 16.0 + 12.0 * layout.scale;
    let main = div()
        .id("visualizer-lyric-main")
        .test_support()
        .w_full()
        .h(px(rows.main))
        .flex_shrink_0()
        .flex()
        .items_end()
        .overflow_hidden()
        .child(fitted_line(line, now, &look, metrics.em));
    let secondary = |value: Option<&str>| {
        let label = value.unwrap_or_default().replace(['\n', '\r'], " ");
        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .h(px(rows.secondary))
            .line_height(px(rows.secondary))
            .text_size(px(rows.secondary_font))
            .text_color(tokens.ink_muted)
            .truncate()
            .child(text!(label))
    };
    Some(
        div()
            .id("visualizer-lyric")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px(px(padding))
            .opacity(1.0 - 0.60 * travel)
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_center()
                    .gap(px(rows.gap))
                    .child(main)
                    .children(layout.layers.romanized.then(|| secondary(line.romanized.as_deref())))
                    .children(
                        layout
                            .layers
                            .translation
                            .then(|| secondary(line.translation.as_deref())),
                    ),
            )
            .into_any_element(),
    )
}
