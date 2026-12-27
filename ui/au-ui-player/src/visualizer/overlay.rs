//! Borderless song info and active synced lyric overlays over the visualiser stage.

use au_contracts::lyrics::SyncLevel;
use au_lyrics::timing::Timing;
use au_ui_kit::sung_line::{SungLook, fitted_line, longest_line_em};
use au_ui_kit::{Tokens, UiCx};
use gpui_kit::{
    AnyElement, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    TestSupportExt as _, div, linear_color_stop, linear_gradient, px, text,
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
        .h(px(140.0))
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

/// Top-left song details. Returns `None` when nothing is loaded.
pub(super) fn info(ui: &UiCx, tokens: &Tokens, narrow: bool) -> Option<AnyElement> {
    let playback = ui.engine.slices().playback.borrow();
    let track = playback.track.as_ref()?;
    let position = playback.position_at(ui.engine.mono_ms());
    let quality = nerds::line(&nerds::Facts::of(&playback, track, position));
    let artists = track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let title = SharedString::from(track.title.clone());

    let mut column = div()
        .id("visualizer-info")
        .test_support()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(2.0))
        .max_w(px(360.0))
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tokens.ink)
                .child(text!(title)),
        );
    if !artists.is_empty() {
        let artists = SharedString::from(artists);
        column = column.child(
            div()
                .truncate()
                .text_size(px(13.5))
                .text_color(tokens.ink_muted)
                .child(text!(artists)),
        );
    }
    if !quality.is_empty() {
        let quality = SharedString::from(quality);
        column = column.child(
            div()
                .truncate()
                .text_size(px(12.0))
                .text_color(tokens.ink_muted)
                .child(text!(quality)),
        );
    }

    let position = if narrow {
        div().absolute().top(px(12.0)).left(px(16.0)).right(px(16.0))
    } else {
        div().absolute().top(px(24.0)).left(px(28.0))
    };
    Some(position.child(column).into_any_element())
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
}

/// Active synced lyric line centred above the control pill, with reading or translation if present.
/// Returns `None` when there are no synced lyrics or no active line at the current position.
pub(super) fn lyric(
    ui: &UiCx,
    full: bool,
    tokens: &Tokens,
    metrics: &mut LyricWidth,
    window: &gpui_kit::Window,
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
    if !metrics.doc.ptr_eq(&weak) {
        metrics.doc = weak;
        metrics.em = longest_line_em(&doc.lines, window);
    }
    let look = SungLook {
        size: px(if full { 24.0 } else { 20.0 }),
        active: tokens.lyric_active,
        idle: tokens.lyric_idle,
        reading: true,
        romanized: lyrics.layers.romanized
            || (line.translation.as_deref().is_none_or(|t| t.trim().is_empty()) && line.romanized.is_some()),
        translation: true,
        max_lines: Some(2),
    };

    Some(
        div()
            .id("visualizer-lyric")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .px(px(28.0))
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
