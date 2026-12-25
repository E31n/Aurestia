//! A title of letters cut out of a newspaper. The letters are ordinary text and stand upright; only their scraps turn.

use std::cell::Cell;
use std::rc::Rc;

use au_theme::skin::{DrawnCutout, DrawnPiece};
use au_ui_kit::colour;
use gpui_kit::{
    AnyElement, App, Bounds, FontWeight, Hsla, InteractiveElement as _, IntoElement as _, ParentElement as _,
    PathBuilder, Pixels, Point, Role, ShapedLine, SharedString, StatefulInteractiveElement as _, Styled as _,
    TextAlign, TextRun, Window, canvas, div, point, px,
};

use super::typography::measure;
use crate::material;

/// Room for the turned scraps and the thread, in sizes of the title.
pub(super) const TALL: f32 = 1.75;
/// Smaller than this the letters say nothing. Then the title is set as usual, which can also be cut.
const SMALLEST: f32 = 0.72;
const GAP: f32 = 0.045;
const SPACE: f32 = 0.32;

/// The letters with their accents, or nothing for a script whose letters are joined or run the other way.
fn letters(words: &str) -> Option<Vec<String>> {
    let mut letters: Vec<String> = Vec::new();
    for ch in words.chars() {
        match ch {
            '\u{300}'..='\u{36f}' | '\u{3099}' | '\u{309a}' | '\u{fe0f}' => match letters.last_mut() {
                Some(last) if last != " " => last.push(ch),
                _ => return None,
            },
            // Latin, Greek and Cyrillic, signs, and the scripts of East Asia.
            ' '..='\u{52f}'
            | '\u{1e00}'..='\u{200a}'
            | '\u{2010}'..='\u{2027}'
            | '\u{202f}'..='\u{205e}'
            | '\u{20a0}'..='\u{214f}'
            | '\u{2600}'..='\u{27bf}'
            | '\u{3000}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7a3}'
            | '\u{ff00}'..='\u{ffef}' => letters.push(if ch.is_whitespace() { " ".into() } else { ch.into() }),
            _ => return None,
        }
    }
    letters.iter().any(|letter| letter != " ").then_some(letters)
}

struct Letter {
    piece: DrawnPiece,
    print: ShapedLine,
    shade: Option<ShapedLine>,
    size: f32,
    /// From the start of the title, with the edge of its scrap.
    x: f32,
    width: f32,
}

struct Title {
    letters: Vec<Letter>,
    width: f32,
    em: f32,
}

fn shape(letter: &str, piece: &DrawnPiece, family: &str, size: f32, ink: Hsla, window: &Window) -> ShapedLine {
    let mut font = gpui_kit::font(SharedString::new(family));
    font.weight = FontWeight(f32::from(piece.font.weight));
    let run = TextRun {
        len: letter.len(),
        font,
        color: ink,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::new(letter), px(size), &[run], None)
}

fn set(letters: &[String], cut: &DrawnCutout, families: &[String], em: f32, window: &Window) -> Title {
    let mut title = Title {
        letters: Vec::with_capacity(letters.len()),
        width: 0.,
        em,
    };
    for letter in letters {
        if letter == " " {
            title.width += SPACE * em;
            continue;
        }
        let place = cut.place(title.letters.len());
        let (piece, family) = (&cut.pieces[place], &families[place]);
        let size = em * piece.scale;
        let print = shape(letter, piece, family, size, colour(piece.ink), window);
        let shade = piece
            .shade
            .map(|shade| shape(letter, piece, family, size, colour(shade), window));
        let edge = if piece.fill.is_some() { 0.09 } else { 0.03 } * size;
        let width = print.width().as_f32() + 2. * edge;
        title.letters.push(Letter {
            piece: piece.clone(),
            print,
            shade,
            size,
            x: title.width,
            width,
        });
        title.width += width + GAP * em;
    }
    title.width -= GAP * em;
    title
}

/// Nothing if the title has to be set the usual way.
pub(super) fn headline(
    words: &str,
    cut: &DrawnCutout,
    folder: Option<&str>,
    (em, align): (Pixels, TextAlign),
    room: &Rc<Cell<Pixels>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let letters = letters(words)?;
    let families: Vec<_> = cut
        .pieces
        .iter()
        .map(|piece| material::family(&piece.font, folder, cx))
        .collect();
    let em = em.as_f32();
    let mut title = set(&letters, cut, &families, em, window);
    let space = room.get().as_f32();
    if space > 0. && title.width > space {
        let fits = (space - 1.) / title.width;
        if fits < SMALLEST {
            return None;
        }
        title = set(&letters, cut, &families, em * fits, window);
    }
    let (thread, pins) = (cut.thread.clone(), cut.pins);
    let paint = canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let spare = bounds.size.width - px(title.width);
            let left = match align {
                TextAlign::Center => spare / 2.,
                TextAlign::Right => spare,
                TextAlign::Left => px(0.),
            };
            let start = point(bounds.origin.x + left, bounds.center().y);
            for letter in &title.letters {
                paint_letter(letter, start, window, cx);
            }
            if let Some(thread) = &thread {
                let width = px(thread.width * title.em);
                paint_thread(&title, start, width, colour(thread.color), pins, window);
            }
        },
    )
    .absolute()
    .inset_0();
    Some(
        div()
            .id("headline")
            .role(Role::Label)
            .aria_label(SharedString::new(words))
            .relative()
            .w_full()
            .h(px(em * TALL))
            .child(measure(room.clone()))
            .child(paint)
            .into_any_element(),
    )
}

fn paint_letter(letter: &Letter, start: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let (piece, size) = (&letter.piece, letter.size);
    let high = size * 1.12;
    let middle = point(
        start.x + px(letter.x + letter.width / 2.),
        start.y - px(piece.rise * size),
    );
    let half = (letter.width / 2. + 0.03 * size, high / 2. - 0.04 * size);
    let (sin, cos) = piece.turn.to_radians().sin_cos();
    let scrap = [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(x, y): (f32, f32)| {
        let (x, y) = (x * half.0, y * half.1);
        middle + point(px(x * cos - y * sin), px(x * sin + y * cos))
    });
    if let Some(fill) = piece.fill {
        draw(PathBuilder::fill(), &scrap, true, colour(fill), window);
    }
    if let Some(edge) = piece.edge {
        draw(
            PathBuilder::stroke(px(0.055 * size)),
            &scrap,
            true,
            colour(edge),
            window,
        );
    }
    let origin = middle - point(letter.print.width() / 2., px(high / 2.));
    let beside = point(px(0.05 * size), px(0.035 * size));
    let shade = letter.shade.iter().map(|line| (line, origin + beside));
    for (line, at) in shade.chain([(&letter.print, origin)]) {
        if let Err(error) = line.paint(at, px(high), TextAlign::Left, None, window, cx) {
            tracing::debug!(%error, "could not draw a letter of a title");
        }
    }
}

fn draw(mut path: PathBuilder, points: &[Point<Pixels>], closed: bool, ink: Hsla, window: &mut Window) {
    path.add_polygon(points, closed);
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}

/// From the first letter to the last, over every second one, along the upper edge where it hides nothing.
fn paint_thread(title: &Title, start: Point<Pixels>, width: Pixels, ink: Hsla, pins: bool, window: &mut Window) {
    let em = title.em;
    let top = -0.6 * em;
    let last = title.letters.len().saturating_sub(1);
    if last == 0 {
        return;
    }
    let mut stops = Vec::new();
    for (i, letter) in title.letters.iter().enumerate() {
        if i % 2 == 0 || i == last {
            let low = [0.02, 0.24, 0.1][i % 3] * em;
            stops.push((letter.x + letter.width / 2., top + low));
        }
    }
    let ends = |x: f32, y: f32, dx: f32, dy: f32| (x + dx * em, y + dy * em);
    if let (Some(&(ax, ay)), Some(&(bx, by))) = (stops.first(), stops.last()) {
        stops.insert(0, ends(ax, ay, -0.55, 0.25));
        stops.push(ends(bx, by, 0.6, -0.1));
    }
    let points: Vec<_> = stops.into_iter().map(|(x, y)| start + point(px(x), px(y))).collect();
    draw(PathBuilder::stroke(width), &points, false, ink, window);
    if !pins {
        return;
    }
    for at in points {
        for (radius, off, ink) in [(0.075, 0., 0x34343a), (0.03, -0.02, 0xeeeeee)] {
            let bounds = Bounds::centered_at(
                at + point(px(off * em), px(off * em)),
                gpui_kit::size(px(2. * radius * em), px(2. * radius * em)),
            );
            window.paint_quad(gpui_kit::fill(bounds, gpui_kit::rgb(ink)).corner_radii(px(radius * em)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_separate_letters_are_cut_out() {
        assert_eq!(letters("Ré 7").expect("latin"), ["R", "é", " ", "7"]);
        assert_eq!(letters("e\u{301}t").expect("a mark stays"), ["e\u{301}", "t"]);
        assert_eq!(letters("Музыка").expect("cyrillic").len(), 6);
        assert_eq!(letters("音楽").expect("chinese").len(), 2);
        for whole in ["موسيقى", "संगीत", "מוזיקה", "", "  "] {
            assert_eq!(letters(whole), None, "{whole}");
        }
    }
}
