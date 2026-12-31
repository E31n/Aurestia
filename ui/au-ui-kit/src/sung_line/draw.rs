//! Laying out and painting one sung line.

mod ruby;

use au_contracts::lyrics::{Cursor, LyricLine};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, DecorationRun, Element, ElementId, Font, FontFallbacks,
    GlobalElementId, Hsla, InspectorElementId, IntoElement, LayoutId, Length, LineLayout, Pixels, Point, ShapedLine,
    SharedString, Size, Style, TextAlign, TextRun, Window, point, px, relative, size,
};

use super::breaks::{self, is_rtl, units, wrap_rows};
use super::fill::{Fill, shares};
use super::{AnnotationStyles, LyricFont, SungLook};

const MAIN_LINE_HEIGHT: f32 = 1.35;
const READING_SCALE: f32 = 0.45;
const READING_LINE_HEIGHT: f32 = 0.75;
const SECONDARY_SCALE: f32 = 0.62;
const SECONDARY_LINE_HEIGHT: f32 = 1.15;
const GAP: f32 = 4.0;

/// One primary row and one fixed slot for each selected secondary layer.
/// Missing lines leave their slot empty instead of moving a neighbour.
#[derive(Clone, Copy)]
pub struct LayerMetrics {
    pub main: f32,
    pub secondary: f32,
    pub secondary_font: f32,
    pub gap: f32,
    pub height: f32,
}

impl LayerMetrics {
    pub fn new(size: f32, romanized: bool, translation: bool) -> Self {
        let extra = u8::from(romanized) + u8::from(translation);
        let main = size * MAIN_LINE_HEIGHT;
        let secondary = size * SECONDARY_LINE_HEIGHT;
        Self {
            main,
            secondary,
            secondary_font: size * SECONDARY_SCALE,
            gap: GAP,
            height: main + f32::from(extra) * (GAP + secondary),
        }
    }

    pub fn main_font(&self, ruby: bool) -> f32 {
        self.main / (MAIN_LINE_HEIGHT + if ruby { READING_LINE_HEIGHT } else { 0. })
    }
}

impl LyricFont {
    pub fn line_height(self, reading: bool) -> f32 {
        let ratio = if reading {
            READING_LINE_HEIGHT / READING_SCALE
        } else {
            SECONDARY_LINE_HEIGHT / SECONDARY_SCALE
        };
        self.size.as_f32() * ratio * if self.roomy { 1.3 } else { 1. }
    }
}

impl AnnotationStyles {
    /// The proportions used by plain and width-fitted lines.
    pub fn scaled(size: f32, bold: bool, italic: bool) -> Self {
        let layer = |scale| LyricFont {
            size: px(size * scale),
            bold,
            italic,
            roomy: false,
        };
        Self {
            reading: layer(READING_SCALE),
            romanized: layer(SECONDARY_SCALE),
            translation: layer(SECONDARY_SCALE),
        }
    }
}

pub(super) fn element(
    line: &LyricLine,
    now: Cursor,
    look: &SungLook,
    longest: Option<f32>,
    annotations: Option<AnnotationStyles>,
) -> AnyElement {
    SungLine {
        line: line.clone(),
        now,
        look: *look,
        longest,
        annotations,
    }
    .into_any_element()
}

struct SungLine {
    line: LyricLine,
    now: Cursor,
    look: SungLook,
    longest: Option<f32>,
    annotations: Option<AnnotationStyles>,
}

fn fitted(mut look: SungLook, longest: Option<f32>, available: Option<Pixels>) -> SungLook {
    if let (Some(em), Some(width)) = (longest, available) {
        let max = look.size.as_f32();
        look.size = px((width.as_f32() / em.max(1.0)).clamp(14.0_f32.min(max), max));
    }
    look
}

/// Measure with the actual lyric font. The result scales with the available
/// width in layout, including when the side panel opens or the window resizes.
pub fn longest_line_em(lines: &[LyricLine], window: &Window) -> f32 {
    let font = lyric_font();
    lines
        .iter()
        .map(|line| {
            shape(window, &line.text, px(24.0), &font, Hsla::default())
                .width()
                .as_f32()
                / 24.0
        })
        .fold(1.0, f32::max)
}

impl Element for SungLine {
    type RequestLayoutState = ();
    type PrepaintState = Option<Prepared>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let line = self.line.clone();
        let now = self.now;
        let look = self.look;
        let longest = self.longest;
        let annotations = self.annotations;
        let style = Style {
            size: Size {
                width: relative(1.0).into(),
                height: Length::Auto,
            },
            ..Style::default()
        };
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let wrap = known.width.or(match available.width {
                AvailableSpace::Definite(width) => Some(width),
                AvailableSpace::MinContent | AvailableSpace::MaxContent => None,
            });
            let built = build(
                &line,
                now,
                &fitted(look, longest, wrap),
                annotations,
                wrap.map(|width| width.as_f32()),
                !crate::motion::Category::Lyrics.enabled(cx),
                window,
            );
            let width = known.width.or(wrap).unwrap_or_else(|| px(built.content_width));
            size(width, built.height)
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        Some(build(
            &self.line,
            self.now,
            &fitted(self.look, self.longest, Some(bounds.size.width)),
            self.annotations,
            Some(bounds.size.width.as_f32()),
            !crate::motion::Category::Lyrics.enabled(cx),
            window,
        ))
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(prepared) = prepaint.as_ref() {
            paint_prepared(prepared, bounds, &self.look, window, cx);
        }
    }
}

struct Prepared {
    rows: Vec<Row>,
    readings: Vec<PlacedRuby>,
    secondary: Vec<PlacedText>,
    height: Pixels,
    content_width: f32,
    main_line_height: Pixels,
    reading_line_height: Pixels,
}

struct Row {
    y: f32,
    units: Vec<PlacedUnit>,
}

struct PlacedUnit {
    unit_index: usize,
    word: Option<usize>,
    x: f32,
    width: f32,
    fill: f32,
    rtl: bool,
    shaped: ShapedLine,
}

struct PlacedRuby {
    shaped: ShapedLine,
    x: f32,
    y: f32,
    width: f32,
    fill: f32,
    rtl: bool,
}

struct PlacedText {
    line_height: Pixels,
    shaped: ShapedLine,
    x: f32,
    y: f32,
}

struct SecondaryText {
    shaped: ShapedLine,
    x: f32,
    width: f32,
}

#[derive(Clone, Copy)]
struct Lit {
    x: f32,
    width: f32,
    share: f32,
    rtl: bool,
}

fn lyric_font() -> Font {
    let mut font = gpui_kit::font(crate::theme::font_family());
    font.fallbacks = Some(FontFallbacks::from_fonts(vec![
        "Noto Sans".to_owned(),
        "Noto Sans CJK JP".to_owned(),
    ]));
    font
}

fn shape(window: &Window, text: &str, size: Pixels, font: &Font, colour: Hsla) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        color: colour,
        ..TextRun::default()
    };
    window
        .text_system()
        .shape_line(SharedString::new(text), size, &[run], None)
}

fn styled_font(base: &Font, bold: bool, italic: bool) -> Font {
    let mut font = base.clone();
    if bold {
        font.weight = gpui_kit::FontWeight::BOLD;
    }
    if italic {
        font.style = gpui_kit::FontStyle::Italic;
    }
    font
}

fn build(
    line: &LyricLine,
    now: Cursor,
    look: &SungLook,
    annotations: Option<AnnotationStyles>,
    max_width: Option<f32>,
    reduced_motion: bool,
    window: &Window,
) -> Prepared {
    let size = look.size.as_f32().max(1.0);
    let main_size = px(size);
    let main_line_height = px(size * MAIN_LINE_HEIGHT);
    let main_height = main_line_height.as_f32();
    let styles = annotations.unwrap_or_else(|| AnnotationStyles::scaled(size, look.bold, look.italic));
    let reading_line_height = px(styles.reading.line_height(true));
    let base = lyric_font();
    let font = styled_font(&base, look.bold, look.italic);
    let text = line.text.as_str();
    let max_width = max_width.map(|width| width.max(0.0));
    let align = window.text_style().text_align;

    let pieces = units(line);
    let mut widths = Vec::with_capacity(pieces.len());
    let mut shaped_lines: Vec<Option<ShapedLine>> = Vec::with_capacity(pieces.len());
    for unit in &pieces {
        let slice = text.get(unit.from..unit.to).unwrap_or("");
        let shaped = shape(window, slice, main_size, &font, look.idle);
        widths.push(shaped.width().as_f32());
        shaped_lines.push(Some(shaped));
    }

    let mut slots = if look.reading && !line.ruby.is_empty() {
        let reading_font = styled_font(&base, styles.reading.bold, styles.reading.italic);
        ruby::slots(
            line,
            &pieces,
            &widths,
            |text| shape(window, text, styles.reading.size, &reading_font, look.idle),
            |text| shape(window, text, main_size, &font, look.idle).width().as_f32(),
        )
    } else {
        Vec::new()
    };
    let band = if slots.iter().any(|slot| slot.reading.is_some()) {
        reading_line_height.as_f32()
    } else {
        0.0
    };
    let mut advances = std::borrow::Cow::Borrowed(widths.as_slice());
    for (index, slot) in slots.iter().enumerate() {
        if slot.before + slot.after > 0. {
            advances.to_mut()[index] += slot.before + slot.after;
        }
    }
    let row_height = main_height + band;
    let row_ranges = ruby::wrap(
        &slots,
        &advances,
        max_width.unwrap_or(f32::INFINITY),
        look.max_lines.unwrap_or(usize::MAX).max(1),
    );
    let row_count = row_ranges.len().max(1);

    let lit = shares(line, now, reduced_motion);
    let mut readings = Vec::new();
    let mut rows = Vec::with_capacity(row_ranges.len());
    let mut content_width = 0.0_f32;
    for (row_index, range) in row_ranges.iter().enumerate() {
        let main_y = row_index as f32 * row_height + band;
        let row_width: f32 = advances
            .get(range.start..range.end)
            .map(|slice| slice.iter().copied().sum())
            .unwrap_or(0.0);
        let first_from = pieces.get(range.start).map(|unit| unit.from).unwrap_or(0);
        let last_to = pieces
            .get(range.end.saturating_sub(1))
            .map(|unit| unit.to)
            .unwrap_or(first_from);
        let row_text = text.get(first_from..last_to).unwrap_or("");
        let row_rtl = is_rtl(row_text);
        let row_left = match max_width {
            Some(max) => match align {
                TextAlign::Left if !row_rtl => 0.0,
                TextAlign::Center => ((max - row_width) / 2.0).max(0.0),
                TextAlign::Left | TextAlign::Right => (max - row_width).max(0.0),
            },
            None => 0.0,
        };
        let mut cursor_x = if row_rtl { row_left + row_width } else { row_left };
        let mut placed_units = Vec::with_capacity(range.len());
        for unit_index in range.clone() {
            let width = widths.get(unit_index).copied().unwrap_or(0.0);
            let advance = advances[unit_index];
            let inset = slots.get(unit_index).map_or(0., |slot| slot.before);
            let x = if row_rtl {
                let x = cursor_x - inset - width;
                cursor_x -= advance;
                x
            } else {
                let x = cursor_x + inset;
                cursor_x += advance;
                x
            };
            let Some(unit) = pieces.get(unit_index) else {
                continue;
            };
            let Some(shaped) = shaped_lines.get_mut(unit_index).and_then(|slot| slot.take()) else {
                continue;
            };
            let slice = text.get(unit.from..unit.to).unwrap_or("");
            let rtl = match unit.word {
                Some(index) => word_is_rtl(line, index),
                None => row_rtl || is_rtl(slice),
            };
            if let Some(reading) = slots.get_mut(unit_index).and_then(|slot| slot.reading.take()) {
                let center = if row_rtl {
                    x + width - reading.base_width / 2.
                } else {
                    x + reading.base_width / 2.
                };
                let reading_width = reading.shaped.width().as_f32();
                let share = match unit.word {
                    Some(index) => lit.words.get(index).copied().unwrap_or(0.0),
                    None if line.words.is_empty() => lit.whole,
                    None => 0.0,
                };
                readings.push(PlacedRuby {
                    shaped: reading.shaped,
                    x: center - reading_width / 2.,
                    y: main_y - band,
                    width: reading_width,
                    fill: share.clamp(0., 1.),
                    rtl,
                });
            }
            placed_units.push(PlacedUnit {
                unit_index,
                word: unit.word,
                x,
                width,
                fill: 0.0,
                rtl,
                shaped,
            });
        }
        content_width = content_width.max(row_width);
        rows.push(Row {
            y: main_y,
            units: placed_units,
        });
    }

    apply_fill(line, &pieces, &widths, &lit, &mut rows);

    let mut y = row_count as f32 * row_height;
    let mut secondary = Vec::new();
    for (visible, text, style) in [
        (look.romanized, line.romanized.as_deref(), styles.romanized),
        (look.translation, line.translation.as_deref(), styles.translation),
    ] {
        let Some(text) = text.filter(|s| visible && !s.trim().is_empty()) else {
            continue;
        };
        let font = styled_font(&base, style.bold, style.italic);
        let rows = secondary_rows(text, max_width, style.size, &font, look.idle, align, window);
        if !rows.is_empty() {
            y += GAP;
        }
        let height = style.line_height(false);
        for row in rows {
            content_width = content_width.max(row.width);
            secondary.push(PlacedText {
                shaped: row.shaped,
                x: row.x,
                y,
                line_height: px(height),
            });
            y += height;
        }
    }

    Prepared {
        rows,
        readings,
        secondary,
        height: px(y),
        content_width,
        main_line_height,
        reading_line_height,
    }
}

fn apply_fill(line: &LyricLine, pieces: &[breaks::Unit], widths: &[f32], shares: &Fill, rows: &mut [Row]) {
    let mut unit_fills = vec![0.0_f32; pieces.len()];
    if line.words.is_empty() {
        let whole = shares.whole.clamp(0.0, 1.0);
        if whole > 0.0 {
            unit_fills.fill(whole);
        }
    } else {
        for (word_index, share) in shares.words.iter().enumerate() {
            let share = share.clamp(0.0, 1.0);
            if share <= 0.0 {
                continue;
            }
            let mut members: Vec<usize> = Vec::new();
            for row in rows.iter() {
                for unit in &row.units {
                    if unit.word == Some(word_index) {
                        members.push(unit.unit_index);
                    }
                }
            }
            if members.is_empty() {
                continue;
            }
            if word_is_rtl(line, word_index) {
                members.reverse();
            }
            let total: f32 = members.iter().filter_map(|index| widths.get(*index)).copied().sum();
            let mut left = share * total;
            for index in members {
                let Some(slot) = unit_fills.get_mut(index) else {
                    continue;
                };
                let width = widths.get(index).copied().unwrap_or(0.0);
                if width <= 0.0 {
                    *slot = 1.0;
                    continue;
                }
                *slot = (left / width).clamp(0.0, 1.0);
                left -= width;
                if left <= 0.0 {
                    break;
                }
            }
        }
    }
    for row in rows.iter_mut() {
        for unit in &mut row.units {
            unit.fill = unit_fills.get(unit.unit_index).copied().unwrap_or(0.0);
        }
    }
}

fn secondary_rows(
    text: &str,
    max_width: Option<f32>,
    size: Pixels,
    font: &Font,
    colour: Hsla,
    align: TextAlign,
    window: &Window,
) -> Vec<SecondaryText> {
    let clean: String = text
        .chars()
        .map(|ch| if matches!(ch, '\n' | '\r') { ' ' } else { ch })
        .collect();
    let text = clean.as_str();
    let pieces = breaks::split(text, |_| None);
    if pieces.is_empty() {
        return Vec::new();
    }
    let mut widths = Vec::with_capacity(pieces.len());
    for unit in &pieces {
        let slice = text.get(unit.from..unit.to).unwrap_or("");
        widths.push(shape(window, slice, size, font, colour).width().as_f32());
    }
    let rows = wrap_rows(&widths, max_width.unwrap_or(f32::INFINITY), usize::MAX);
    let mut out = Vec::with_capacity(rows.len());
    for range in rows {
        let from = pieces.get(range.start).map(|unit| unit.from).unwrap_or(0);
        let to = pieces
            .get(range.end.saturating_sub(1))
            .map(|unit| unit.to)
            .unwrap_or(from);
        let slice = text.get(from..to).unwrap_or("").trim_end();
        if slice.is_empty() {
            continue;
        }
        let rtl = is_rtl(slice);
        let shaped = shape(window, slice, size, font, colour);
        let width = shaped.width().as_f32();
        let x = match max_width {
            Some(max) => match align {
                TextAlign::Left if !rtl => 0.0,
                TextAlign::Center => ((max - width) / 2.0).max(0.0),
                TextAlign::Left | TextAlign::Right => (max - width).max(0.0),
            },
            None => 0.0,
        };
        out.push(SecondaryText { shaped, x, width });
    }
    out
}

fn word_is_rtl(line: &LyricLine, index: usize) -> bool {
    line.words
        .get(index)
        .and_then(|word| line.text.get(word.from as usize..word.to as usize))
        .is_some_and(is_rtl)
}

fn paint_prepared(prepared: &Prepared, bounds: Bounds<Pixels>, look: &SungLook, window: &mut Window, cx: &mut App) {
    let origin = bounds.origin;
    for row in &prepared.rows {
        let row_y = origin.y + px(row.y);
        for unit in &row.units {
            let at = point(origin.x + px(unit.x), row_y);
            paint_text(&unit.shaped, at, prepared.main_line_height, look.idle, window, cx);
        }
    }
    for row in &prepared.rows {
        let row_y = origin.y + px(row.y);
        for unit in &row.units {
            if unit.fill <= 0.0 {
                continue;
            }
            let at = point(origin.x, row_y);
            let lit = Lit {
                x: unit.x,
                width: unit.width,
                share: unit.fill,
                rtl: unit.rtl,
            };
            paint_lit(
                &unit.shaped,
                at,
                prepared.main_line_height,
                &lit,
                look.active,
                window,
                cx,
            );
        }
    }
    for reading in &prepared.readings {
        let at = point(origin.x, origin.y + px(reading.y));
        paint_text(
            &reading.shaped,
            point(origin.x + px(reading.x), at.y),
            prepared.reading_line_height,
            look.idle,
            window,
            cx,
        );
        if reading.fill > 0.0 {
            let lit = Lit {
                x: reading.x,
                width: reading.width,
                share: reading.fill,
                rtl: reading.rtl,
            };
            paint_lit(
                &reading.shaped,
                at,
                prepared.reading_line_height,
                &lit,
                look.active,
                window,
                cx,
            );
        }
    }
    for row in &prepared.secondary {
        paint_text(
            &row.shaped,
            point(origin.x + px(row.x), origin.y + px(row.y)),
            row.line_height,
            look.idle,
            window,
            cx,
        );
    }
}

fn paint_text(
    shaped: &ShapedLine,
    origin: Point<Pixels>,
    line_height: Pixels,
    colour: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let layout: &LineLayout = shaped;
    let decoration = [DecorationRun {
        len: u32::try_from(shaped.len()).unwrap_or(u32::MAX),
        color: colour,
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
    if let Err(error) = layout.paint(origin, line_height, TextAlign::Left, None, &decoration, window, cx) {
        tracing::debug!(%error, "the sung line could not be painted");
    }
}

fn paint_lit(
    shaped: &ShapedLine,
    at: Point<Pixels>,
    line_height: Pixels,
    lit: &Lit,
    colour: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let share = lit.share.clamp(0.0, 1.0);
    if share <= 0.0 {
        return;
    }
    let origin = point(at.x + px(lit.x), at.y);
    if share >= 0.999 {
        paint_text(shaped, origin, line_height, colour, window, cx);
        return;
    }
    let clip_x = if lit.rtl {
        lit.x + lit.width * (1.0 - share)
    } else {
        lit.x
    };
    let clip_width = lit.width * share;
    if clip_width <= 0.0 {
        return;
    }
    let mask = ContentMask {
        bounds: Bounds {
            origin: point(at.x + px(clip_x), at.y),
            size: size(px(clip_width), line_height),
        },
    };
    window.with_content_mask(Some(mask), |window| {
        paint_text(shaped, origin, line_height, colour, window, cx);
    });
}
