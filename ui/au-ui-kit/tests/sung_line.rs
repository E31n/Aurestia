//! Tests for the sung line: fill, wrapping, layers, reduced motion and pictures.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::borrow::Cow;
use std::sync::Arc;

use au_contracts::lyrics::{Cursor, LyricLine, LyricWord, LyricsDoc, LyricsOrigin, Ruby, SyncLevel, Voice};
use au_contracts::theme::ThemeMode;
use au_lyrics::timing::Timing;
use au_ui_kit::Tokens;
use au_ui_kit::sung_line::{
    AnnotationStyles, Fill, SungLook, is_rtl, shares, styled_line, sung_line, units, wrap_rows,
};
use au_ui_kit::testing::{draw, shot, theme};
use gpui_kit::{
    App, AppContext as _, Context, Hsla, IntoElement, ParentElement as _, Pixels, Render, Styled as _, Window, div, px,
    size,
};
use image::RgbaImage;

#[derive(Clone, Copy)]
struct Canvas {
    width: u32,
    height: u32,
    column: f32,
    motion: bool,
}

struct Rows {
    lines: Vec<LyricLine>,
    cursors: Vec<Cursor>,
    look: SungLook,
    styles: Option<AnnotationStyles>,
    width: Pixels,
    background: Hsla,
}

impl Render for Rows {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut column = div().flex().flex_col().w(self.width).bg(self.background);
        for (line, cursor) in self.lines.iter().zip(self.cursors.iter()) {
            column = column.child(match self.styles {
                Some(styles) => styled_line(line, *cursor, &self.look, styles),
                None => sung_line(line, *cursor, &self.look),
            });
        }
        div().size_full().bg(self.background).child(column)
    }
}

struct Scene {
    line: LyricLine,
    cursor: Cursor,
    look: SungLook,
    padding: f32,
    background: Hsla,
}

impl Render for Scene {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(self.background)
            .p(px(self.padding))
            .child(sung_line(&self.line, self.cursor, &self.look))
    }
}

fn dark_tokens() -> Tokens {
    let slice = theme(ThemeMode::Dark);
    Tokens::from(&*slice.tokens)
}

fn look_for(size: f32) -> SungLook {
    let tokens = dark_tokens();
    SungLook {
        size: px(size),
        active: tokens.lyric_active,
        idle: tokens.lyric_idle,
        reading: false,
        romanized: false,
        translation: false,
        bold: false,
        italic: false,
        max_lines: None,
    }
}

fn line(text: &str, words: Vec<LyricWord>) -> LyricLine {
    LyricLine {
        start_ms: 0,
        end_ms: 0,
        text: text.to_owned(),
        words,
        voice: Voice::Main,
        ruby: Vec::new(),
        romanized: None,
        translation: None,
    }
}

fn word_of(text: &str, token: &str, start_ms: u32, end_ms: u32) -> LyricWord {
    let from = text.find(token).expect("the token is in the line");
    LyricWord {
        start_ms,
        end_ms,
        from: from as u32,
        to: (from + token.len()) as u32,
    }
}

fn timing_for(line: LyricLine) -> Timing {
    let doc = LyricsDoc {
        origin: LyricsOrigin::Embedded,
        sync: SyncLevel::Word,
        lang: None,
        lines: vec![line],
        credits: Vec::new(),
    };
    Timing::new(Arc::new(doc), 0)
}

fn load_japanese_font(cx: &mut App) {
    let bytes = Cow::Borrowed(include_bytes!("fonts/NotoSansCJKJP-Regular.otf").as_slice());
    cx.text_system()
        .add_fonts(vec![bytes])
        .expect("the Japanese test font loads");
}

fn draw_rows(lines: Vec<LyricLine>, cursors: Vec<Cursor>, look: SungLook, canvas: &Canvas) -> RgbaImage {
    draw_styled_rows(lines, cursors, look, canvas, None)
}

fn draw_styled_rows(
    lines: Vec<LyricLine>,
    cursors: Vec<Cursor>,
    look: SungLook,
    canvas: &Canvas,
    styles: Option<AnnotationStyles>,
) -> RgbaImage {
    let Canvas {
        width,
        height,
        column,
        motion,
    } = *canvas;
    let background = dark_tokens().background;
    draw(
        size(px(width as f32), px(height as f32)),
        ThemeMode::Dark,
        move |_window, cx| {
            cx.set_reduce_motion(!motion);
            load_japanese_font(cx);
            cx.new(|_| Rows {
                lines,
                cursors,
                look,
                styles,
                width: px(column),
                background,
            })
            .into()
        },
    )
    .expect("the sung line is drawn")
}

fn brightness(pixel: &image::Rgba<u8>) -> u32 {
    let [red, green, blue, _] = pixel.0;
    u32::from(red) + u32::from(green) + u32::from(blue)
}

fn is_ink(pixel: &image::Rgba<u8>) -> bool {
    brightness(pixel) > 110
}

fn is_bright(pixel: &image::Rgba<u8>) -> bool {
    brightness(pixel) > 500
}

fn positions(image: &RgbaImage, y0: u32, y1: u32, test: impl Fn(&image::Rgba<u8>) -> bool) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    let top = y0.min(image.height());
    let bottom = y1.min(image.height());
    for y in top..bottom {
        for x in 0..image.width() {
            if test(image.get_pixel(x, y)) {
                found.push((x, y));
            }
        }
    }
    found
}

fn x_range(points: &[(u32, u32)]) -> Option<(u32, u32)> {
    let first = points.first()?;
    let mut left = first.0;
    let mut right = first.0;
    for &(x, _) in points {
        left = left.min(x);
        right = right.max(x);
    }
    Some((left, right))
}

fn bottom(points: &[(u32, u32)]) -> Option<u32> {
    points.iter().map(|&(_, y)| y).max()
}

fn columns(points: &[(u32, u32)], gap: u32) -> Vec<(u32, u32)> {
    let mut xs: Vec<u32> = points.iter().map(|&(x, _)| x).collect();
    xs.sort_unstable();
    xs.dedup();
    let mut out = Vec::new();
    let Some(&first) = xs.first() else {
        return out;
    };
    let mut start = first;
    let mut end = first;
    for x in xs.into_iter().skip(1) {
        if x <= end + gap {
            end = x;
        } else {
            out.push((start, end));
            start = x;
            end = x;
        }
    }
    out.push((start, end));
    out
}

fn row_groups(points: &[(u32, u32)], gap: u32) -> usize {
    let mut ys: Vec<u32> = points.iter().map(|&(_, y)| y).collect();
    ys.sort_unstable();
    ys.dedup();
    let Some(&first) = ys.first() else {
        return 0;
    };
    let mut groups = 1;
    let mut end = first;
    for y in ys.into_iter().skip(1) {
        if y > end + gap {
            groups += 1;
        }
        end = y;
    }
    groups
}

fn band(index: usize, row_height: f32) -> (u32, u32) {
    let top = (index as f32 * row_height).floor() as u32;
    let down = ((index + 1) as f32 * row_height).ceil() as u32;
    (top, down)
}

fn spaced_japanese_line() -> LyricLine {
    let text = "星  が  夜  を  歌  う";
    let star = text.find('星').expect("the star is in the line");
    let uta = text.find('歌').expect("the song is in the line");
    let mut lyric = line(text, Vec::new());
    lyric.ruby = vec![
        Ruby {
            from: star as u32,
            to: (star + '星'.len_utf8()) as u32,
            reading: "ほし".to_owned(),
        },
        Ruby {
            from: uta as u32,
            to: (uta + '歌'.len_utf8()) as u32,
            reading: "うた".to_owned(),
        },
    ];
    lyric
}

fn japanese_line() -> LyricLine {
    let text = "星が夜を歌う";
    let star = text.find('星').expect("the star is in the line");
    let yoru = text.find('夜').expect("the night is in the line");
    let uta = text.find('歌').expect("the song is in the line");
    let mut lyric = line(
        text,
        vec![
            word_of(text, "星が", 1000, 1800),
            word_of(text, "夜を", 1800, 2600),
            word_of(text, "歌う", 2600, 3400),
        ],
    );
    lyric.ruby = vec![
        Ruby {
            from: star as u32,
            to: (star + '星'.len_utf8()) as u32,
            reading: "ほし".to_owned(),
        },
        Ruby {
            from: yoru as u32,
            to: (yoru + '夜'.len_utf8()) as u32,
            reading: "よる".to_owned(),
        },
        Ruby {
            from: uta as u32,
            to: (uta + '歌'.len_utf8()) as u32,
            reading: "うた".to_owned(),
        },
    ];
    lyric
}

#[test]
fn word_fills_as_it_is_sung() {
    for (text, rtl) in [("moon", false), ("ابجد", true)] {
        assert_eq!(is_rtl(text), rtl, "the direction of {text}");
        let lyric = line(
            text,
            vec![LyricWord {
                start_ms: 1000,
                end_ms: 2000,
                from: 0,
                to: text.len() as u32,
            }],
        );
        let timing = timing_for(lyric.clone());
        let mut cursors = Vec::new();
        for moment in 0..20_u32 {
            let ms = 1000 + (moment * 1000) / 19;
            let cursor = timing.at(ms);
            let fill = shares(&lyric, cursor, false);
            let expected = (ms - 1000) as f32 / 1000.0;
            assert_eq!(fill.words.len(), 1);
            let share = fill.words[0];
            assert!(
                (share - expected).abs() < 1e-4,
                "{text} at {ms} ms: share {share} is not {expected}"
            );
            cursors.push(cursor);
        }

        let size = 32.0;
        let row_height: f32 = size * 1.35;
        let canvas = Canvas {
            width: 320,
            height: (row_height * 20.0).ceil() as u32 + 2,
            column: 320.0,
            motion: true,
        };
        let picture = draw_rows(vec![lyric; 20], cursors, look_for(size), &canvas);
        let spans: Vec<Option<(u32, u32)>> = (0..20)
            .map(|index| {
                let (y0, y1) = band(index, row_height);
                x_range(&positions(&picture, y0, y1, is_bright))
            })
            .collect();
        assert!(spans[0].is_none(), "{text}: nothing is sung at the start");
        for (index, span) in spans.iter().enumerate().skip(4) {
            let current = (*span).expect("a sung word has active pixels");
            if index >= 5 {
                let previous = spans[index - 1].expect("the previous moment has active pixels");
                assert!(
                    current.0 <= previous.0 && current.1 >= previous.1,
                    "{text}: the lit part grows at moment {index}: {previous:?} -> {current:?}"
                );
            }
        }
        let mid = spans[9].expect("the middle moment has active pixels");
        let full = spans[19].expect("the end is fully active");
        if rtl {
            assert!(
                mid.1 >= full.1.saturating_sub(3),
                "{text}: right-to-left fill keeps its right edge: {mid:?} vs {full:?}"
            );
            assert!(
                mid.0 > full.0 + 4,
                "{text}: right-to-left fill grows from the right: {mid:?} vs {full:?}"
            );
        } else {
            assert!(
                mid.0 <= full.0 + 3,
                "{text}: left-to-right fill keeps its left edge: {mid:?} vs {full:?}"
            );
            assert!(
                mid.1 < full.1.saturating_sub(4),
                "{text}: left-to-right fill grows to the right: {mid:?} vs {full:?}"
            );
        }
    }
}

#[test]
fn line_without_words_lights_up_as_a_whole() {
    let lyric = line("a line without word timings", Vec::new());
    let active = Cursor {
        line: Some(7),
        word: None,
        word_progress: 0.0,
    };
    let idle = Cursor::default();
    assert_eq!(
        shares(&lyric, active, false),
        Fill {
            whole: 1.0,
            words: Vec::new()
        }
    );
    assert_eq!(
        shares(&lyric, active, true),
        Fill {
            whole: 1.0,
            words: Vec::new()
        }
    );
    assert_eq!(
        shares(&lyric, idle, false),
        Fill {
            whole: 0.0,
            words: Vec::new()
        }
    );

    let size = 24.0;
    let row_height: f32 = size * 1.35;
    let canvas = Canvas {
        width: 520,
        height: (row_height * 2.0).ceil() as u32 + 2,
        column: 520.0,
        motion: true,
    };
    let picture = draw_rows(vec![lyric.clone(), lyric], vec![active, idle], look_for(size), &canvas);
    let (active_top, active_bottom) = band(0, row_height);
    let (idle_top, idle_bottom) = band(1, row_height);
    let active_ink = positions(&picture, active_top, active_bottom, is_ink);
    let active_bright = positions(&picture, active_top, active_bottom, is_bright);
    let idle_ink = positions(&picture, idle_top, idle_bottom, is_ink);
    let idle_bright = positions(&picture, idle_top, idle_bottom, is_bright);
    assert!(!active_ink.is_empty());
    assert!(
        !active_bright.is_empty(),
        "the whole active line is in the active colour"
    );
    assert!(!idle_ink.is_empty());
    assert!(idle_bright.is_empty(), "the idle line is in the idle colour");
    let lit = x_range(&active_bright).expect("active pixels");
    let whole = x_range(&active_ink).expect("ink pixels");
    assert!(
        lit.0 <= whole.0 + 3 && lit.1 + 3 >= whole.1,
        "every character of the line is active: {lit:?} vs {whole:?}"
    );
}

#[test]
fn reading_sits_over_the_right_characters() {
    let lyric = spaced_japanese_line();
    let size = 36.0;
    let band = size * 0.75;
    let main_height = size * 1.35;
    let canvas = Canvas {
        width: 520,
        height: 160,
        column: 520.0,
        motion: true,
    };
    let mut look = look_for(size);
    look.reading = true;
    let with_reading = draw_rows(vec![lyric.clone()], vec![Cursor::default()], look, &canvas);
    look.reading = false;
    let without_reading = draw_rows(vec![lyric], vec![Cursor::default()], look, &canvas);

    let main_points = positions(
        &with_reading,
        band.ceil() as u32,
        (band + main_height).ceil() as u32,
        is_ink,
    );
    let main_columns = columns(&main_points, 8);
    assert_eq!(
        main_columns.len(),
        6,
        "six characters stand in their own columns: {main_columns:?}"
    );
    let reading_points = positions(&with_reading, 0, band.floor() as u32, is_ink);
    let reading_columns = columns(&reading_points, 12);
    assert_eq!(
        reading_columns.len(),
        2,
        "two readings stand above: {reading_columns:?}"
    );
    let near = |reading: (u32, u32), characters: (u32, u32)| {
        let centre = (reading.0 as f32 + reading.1 as f32) / 2.0;
        let low = characters.0 as f32 - 5.0;
        let high = characters.1 as f32 + 5.0;
        (low..=high).contains(&centre)
    };
    assert!(
        near(reading_columns[0], main_columns[0]),
        "ほし sits over 星: {:?} over {:?}",
        reading_columns[0],
        main_columns[0]
    );
    assert!(
        near(reading_columns[1], main_columns[4]),
        "うた sits over 歌: {:?} over {:?}",
        reading_columns[1],
        main_columns[4]
    );

    let on = bottom(&positions(&with_reading, 0, canvas.height, is_ink)).expect("ink with reading");
    let off = bottom(&positions(&without_reading, 0, canvas.height, is_ink)).expect("ink without reading");
    let shift = on as f32 - off as f32;
    assert!(
        (shift - band).abs() <= 2.0,
        "the reading adds a band above the line: shift {shift}, band {band}"
    );
}

#[test]
fn romanization_and_translation_below_each_switchable() {
    let mut lyric = line("the lantern hums", Vec::new());
    lyric.romanized = Some("the lantern hums".to_owned());
    lyric.translation = Some("the lantern hums again".to_owned());
    let size = 28.0;
    let main_height = size * 1.35;
    let canvas = Canvas {
        width: 520,
        height: 240,
        column: 520.0,
        motion: true,
    };
    let base = look_for(size);
    let render = |romanized: bool, translation: bool| {
        let mut look = base;
        look.romanized = romanized;
        look.translation = translation;
        draw_rows(vec![lyric.clone()], vec![Cursor::default()], look, &canvas)
    };
    let off = render(false, false);
    let romanized = render(true, false);
    let translated = render(false, true);
    let both = render(true, true);
    let below = |picture: &RgbaImage| positions(picture, main_height.ceil() as u32, picture.height(), is_ink);
    let main_top = |picture: &RgbaImage| positions(picture, 0, main_height.floor() as u32, is_ink);

    assert!(below(&off).is_empty(), "nothing below the line without the layers");
    assert!(!below(&romanized).is_empty(), "romanisation sits below");
    assert!(!below(&translated).is_empty(), "translation sits below");
    assert_eq!(main_top(&off), main_top(&romanized), "the main line stays put");
    assert_eq!(main_top(&off), main_top(&translated), "the main line stays put");
    let bottom_of = |points: &[(u32, u32)]| bottom(points).unwrap_or(0);
    let both_bottom = bottom_of(&below(&both));
    assert!(
        both_bottom > bottom_of(&below(&romanized)) + 8,
        "translation comes below romanisation"
    );
    assert!(
        both_bottom > bottom_of(&below(&translated)) + 8,
        "romanisation comes below the translation when both are on"
    );
    assert_eq!(
        row_groups(&below(&both), 4),
        2,
        "romanisation and translation are two rows below the line"
    );
}

#[test]
fn independent_subtitle_sizes_affect_both_paint_and_placement() {
    let mut lyric = line("rise", Vec::new());
    lyric.romanized = Some("bright".into());
    lyric.translation = Some("bright".into());
    let mut look = look_for(20.);
    look.romanized = true;
    look.translation = true;
    let canvas = Canvas {
        width: 400,
        height: 200,
        column: 400.,
        motion: false,
    };
    let mut styles = AnnotationStyles::scaled(20., false, false);
    styles.romanized.size = px(12.);
    styles.translation.size = px(36.);
    styles.translation.bold = true;
    styles.translation.italic = true;
    let render = |styles| {
        draw_styled_rows(
            vec![lyric.clone()],
            vec![Cursor::default()],
            look,
            &canvas,
            Some(styles),
        )
    };
    let image = render(styles);
    let split = (27. + 4. + styles.romanized.line_height(false)) as u32;
    let upper = positions(&image, 28, split, is_ink);
    let lower = positions(&image, split, canvas.height, is_ink);
    let width = |points: &[(u32, u32)]| {
        let (left, right) = x_range(points).expect("the subtitle is visible");
        right - left
    };
    assert!(width(&lower) > 2 * width(&upper));
    styles.translation.roomy = true;
    let roomy = render(styles);
    assert_eq!(positions(&image, 0, split, is_ink), positions(&roomy, 0, split, is_ink));
    assert!(bottom(&positions(&roomy, split, canvas.height, is_ink)) > bottom(&lower));
}

#[test]
fn enlarged_readings_wrap_with_their_characters() {
    let mut lyric = line("星歌", Vec::new());
    lyric.ruby = vec![
        Ruby {
            from: 0,
            to: 3,
            reading: "ほし".into(),
        },
        Ruby {
            from: 3,
            to: 6,
            reading: "うた".into(),
        },
    ];
    let mut look = look_for(20.);
    look.reading = true;
    let canvas = Canvas {
        width: 160,
        height: 190,
        column: 90.,
        motion: false,
    };
    let mut styles = AnnotationStyles::scaled(20., false, false);
    styles.reading.size = px(30.);
    let image = draw_styled_rows(vec![lyric], vec![Cursor::default()], look, &canvas, Some(styles));
    for top in [0, 77] {
        let reading = positions(&image, top, top + 50, is_ink);
        let base = positions(&image, top + 50, top + 77, is_ink);
        let (left, right) = x_range(&reading).expect("a reading on each row");
        let (start, end) = x_range(&base).expect("a character below each reading");
        assert!(left < start && end < right && right < 90);
    }
}

#[test]
fn long_line_wraps_between_words() {
    let text = "winter summer autumn spring";
    let lyric = line(
        text,
        vec![
            word_of(text, "winter", 1000, 2000),
            word_of(text, "summer", 2000, 3000),
            word_of(text, "autumn", 3000, 4000),
            word_of(text, "spring", 4000, 5000),
        ],
    );
    let parts = units(&lyric);
    assert_eq!(parts.len(), 4, "one piece per word");
    for (index, part) in parts.iter().enumerate() {
        assert_eq!(part.word, Some(index));
    }
    assert_eq!(parts[0].from, 0);
    assert_eq!(parts[3].to, text.len());
    assert_eq!(
        wrap_rows(&[100.0, 80.0, 90.0, 60.0], 190.0, 4),
        vec![0..2, 2..4],
        "breaks fall between words"
    );
    let capped = wrap_rows(&[100.0, 80.0, 90.0, 60.0], 190.0, 1);
    assert_eq!(capped.len(), 1, "max_lines drops the rows that do not fit");
    assert_eq!(capped[0], 0..2);

    let cjk = line("あいう。", Vec::new());
    let cjk_parts = units(&cjk);
    assert_eq!(cjk_parts.len(), 3, "Japanese breaks between characters");
    assert_eq!(
        &cjk.text[cjk_parts[2].from..cjk_parts[2].to],
        "う。",
        "。 stays with う"
    );
    assert_eq!(wrap_rows(&[20.0; 3], 45.0, 8), vec![0..2, 2..3]);
    let opening = line("あ「い", Vec::new());
    let opening_parts = units(&opening);
    assert_eq!(opening_parts.len(), 2);
    assert_eq!(
        &opening.text[opening_parts[1].from..opening_parts[1].to],
        "「い",
        "「 stays with い"
    );

    let timing = timing_for(lyric.clone());
    let size = 28.0;
    let row_height: f32 = size * 1.35;
    let canvas = Canvas {
        width: 320,
        height: 220,
        column: 40.0,
        motion: true,
    };
    let render = |ms: u32| draw_rows(vec![lyric.clone()], vec![timing.at(ms)], look_for(size), &canvas);
    let start = render(4000);
    let middle = render(4500);
    let full = render(5000);
    let (last_top, last_bottom) = band(3, row_height);
    let start_last = positions(&start, last_top, last_bottom, is_bright);
    let middle_last = positions(&middle, last_top, last_bottom, is_bright);
    let full_last = positions(&full, last_top, last_bottom, is_bright);
    assert!(start_last.is_empty(), "the last wrapped word is not sung at its start");
    let mid = x_range(&middle_last).expect("the last word is partly sung");
    let end = x_range(&full_last).expect("the last word is fully sung");
    assert!(
        mid.0 <= end.0 + 2 && mid.1 + 2 < end.1,
        "the fill of a wrapped word follows its row: {mid:?} vs {end:?}"
    );
    for row in 0..3 {
        let (top, down) = band(row, row_height);
        assert!(
            !positions(&start, top, down, is_bright).is_empty(),
            "earlier wrapped row {row} is already sung"
        );
    }
    let mut capped = look_for(size);
    capped.max_lines = Some(1);
    let one_row = draw_rows(vec![lyric.clone()], vec![timing.at(4000)], capped, &canvas);
    assert!(
        positions(&one_row, row_height.ceil() as u32, one_row.height(), is_ink).is_empty(),
        "max_lines leaves out the rows that do not fit"
    );
}

#[test]
fn reduced_motion() {
    let lyric = line(
        "calm sea",
        vec![
            LyricWord {
                start_ms: 1000,
                end_ms: 2000,
                from: 0,
                to: 4,
            },
            LyricWord {
                start_ms: 2000,
                end_ms: 3000,
                from: 5,
                to: 8,
            },
        ],
    );
    let halfway = Cursor {
        line: Some(0),
        word: Some(1),
        word_progress: 0.25,
    };
    assert_eq!(shares(&lyric, halfway, false).words, vec![1.0, 0.25]);
    assert_eq!(shares(&lyric, halfway, true).words, vec![1.0, 1.0]);
    let start = Cursor {
        line: Some(0),
        word: Some(0),
        word_progress: 0.0,
    };
    assert_eq!(shares(&lyric, start, false).words, vec![0.0, 0.0]);
    assert_eq!(shares(&lyric, start, true).words, vec![1.0, 0.0]);

    let echo = line(
        "echo",
        vec![LyricWord {
            start_ms: 1000,
            end_ms: 2000,
            from: 0,
            to: 4,
        }],
    );
    let timing = timing_for(echo.clone());
    let look = look_for(24.0);
    let canvas = Canvas {
        width: 260,
        height: 60,
        column: 260.0,
        motion: true,
    };
    let mut reduced = canvas;
    reduced.motion = false;
    let half_motion = draw_rows(vec![echo.clone()], vec![timing.at(1300)], look, &canvas);
    let full_motion = draw_rows(vec![echo.clone()], vec![timing.at(2000)], look, &canvas);
    let half_reduced = draw_rows(vec![echo.clone()], vec![timing.at(1300)], look, &reduced);
    let start_reduced = draw_rows(vec![echo], vec![timing.at(1000)], look, &reduced);
    assert_eq!(half_reduced, full_motion, "with reduced motion a word changes at once");
    assert_eq!(
        start_reduced, full_motion,
        "with reduced motion a word is active from its first moment"
    );
    assert_ne!(half_motion, full_motion, "with motion the word fills gradually");
}

#[test]
fn japanese_with_readings_picture() {
    let lyric = japanese_line();
    let timing = timing_for(lyric.clone());
    let cursor = timing.at(2200);
    let mut look = look_for(40.0);
    look.reading = true;
    let background = dark_tokens().background;
    shot(
        "sung_line/japanese",
        size(px(720.0), px(260.0)),
        ThemeMode::Dark,
        move |_window, cx| {
            cx.set_reduce_motion(false);
            load_japanese_font(cx);
            cx.new(|_| Scene {
                line: lyric,
                cursor,
                look,
                padding: 32.0,
                background,
            })
            .into()
        },
    );
}

#[test]
fn english_mid_word_picture() {
    let text = "lantern light";
    let lyric = line(
        text,
        vec![word_of(text, "lantern", 1000, 2400), word_of(text, "light", 2400, 3600)],
    );
    let timing = timing_for(lyric.clone());
    let cursor = timing.at(1700);
    let look = look_for(40.0);
    let background = dark_tokens().background;
    shot(
        "sung_line/english-mid-word",
        size(px(720.0), px(180.0)),
        ThemeMode::Dark,
        move |_window, cx| {
            cx.set_reduce_motion(false);
            load_japanese_font(cx);
            cx.new(|_| Scene {
                line: lyric,
                cursor,
                look,
                padding: 32.0,
                background,
            })
            .into()
        },
    );
}
