//! What makes a card more than a plain rectangle, and titles cut out of a newspaper.

use au_contracts::home::{Cutout, FontRef, Point, Skin, Stroke};
use au_contracts::theme::{Rgba, ThemeTokens};

use super::color::{checked, lookup, paint};
use super::resolve::DrawnStroke;
use super::{SkinProblem, problem, variant_name};

/// Further than this a card would lie on its neighbours.
const LEAN: f32 = 8.0;
const PIECES: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnPiece {
    pub font: FontRef,
    pub ink: Rgba,
    pub fill: Option<Rgba>,
    pub edge: Option<Rgba>,
    pub shade: Option<Rgba>,
    pub turn: f32,
    pub rise: f32,
    pub scale: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnCutout {
    /// The first one is for the first letter, the others take turns. Never empty.
    pub pieces: Vec<DrawnPiece>,
    pub scale: f32,
    pub thread: Option<DrawnStroke>,
    pub pins: bool,
}

impl DrawnCutout {
    /// Which scrap the letter at this place gets. It is always the same one, so a title never jumps.
    pub fn place(&self, letter: usize) -> usize {
        let others = self.pieces.len().saturating_sub(1);
        if letter == 0 || others == 0 {
            0
        } else {
            1 + (letter - 1) % others
        }
    }
}

pub(super) fn cutout(cutout: &Cutout, t: &ThemeTokens) -> Option<DrawnCutout> {
    if cutout.pieces.is_empty() {
        return None;
    }
    let color = |name: &Option<String>| name.as_ref().and_then(|name| lookup(name, t));
    Some(DrawnCutout {
        pieces: cutout
            .pieces
            .iter()
            .take(PIECES)
            .map(|piece| DrawnPiece {
                font: piece.font.clone(),
                ink: lookup(&piece.ink, t).unwrap_or(t.ink),
                fill: color(&piece.fill),
                edge: color(&piece.edge),
                shade: color(&piece.shade),
                turn: piece.turn,
                rise: piece.rise,
                scale: piece.scale,
            })
            .collect(),
        scale: cutout.scale,
        thread: cutout.thread.as_ref().map(|thread| DrawnStroke {
            color: lookup(&thread.color, t).unwrap_or(t.accent),
            width: thread.width,
        }),
        pins: cutout.pins,
    })
}

pub(super) fn check(skin: &Skin, t: &ThemeTokens, problems: &mut Vec<SkinProblem>) {
    for (&variant, look) in &skin.looks {
        let at = format!("looks.{}", variant_name(variant));
        if let Some(lean) = &look.lean {
            check_lean(lean, &format!("{at}.lean"), problems);
        }
        if let Some(glow) = &look.glow {
            check_stroke(glow, 10.0, &format!("{at}.glow"), t, problems);
        }
        if look.cutout && skin.cutout.is_none() {
            problems.push(problem(format!("{at}.cutout"), "the skin has no pieces to cut from"));
        }
    }
    if !(0.5..=2.0).contains(&skin.fonts.label_scale) {
        problems.push(problem("fonts.labelScale", "expected 0.5 to 2"));
    }
    if let Some(cutout) = &skin.cutout {
        check_cutout(skin, cutout, t, problems);
    }
}

fn check_lean(lean: &[Point; 4], at: &str, problems: &mut Vec<SkinProblem>) {
    let near = |v: f32| (-LEAN..=LEAN).contains(&v);
    if !lean.iter().all(|corner| near(corner.x) && near(corner.y)) {
        problems.push(problem(at, "expected corners moved by at most 8 units"));
    }
}

fn check_stroke(stroke: &Stroke, widest: f32, at: &str, t: &ThemeTokens, problems: &mut Vec<SkinProblem>) {
    checked(&stroke.color, t, &format!("{at}.color"), problems);
    if !(0.0..=widest).contains(&stroke.width) {
        problems.push(problem(
            format!("{at}.width"),
            format!("expected a width from 0 to {widest}"),
        ));
    }
}

fn check_cutout(skin: &Skin, cutout: &Cutout, t: &ThemeTokens, problems: &mut Vec<SkinProblem>) {
    if cutout.pieces.is_empty() || cutout.pieces.len() > PIECES {
        problems.push(problem("cutout.pieces", "expected 1 to 12 pieces"));
    }
    if !(0.5..=2.0).contains(&cutout.scale) {
        problems.push(problem("cutout.scale", "expected 0.5 to 2"));
    }
    if let Some(thread) = &cutout.thread {
        check_stroke(thread, 0.5, "cutout.thread", t, problems);
    }
    for (index, piece) in cutout.pieces.iter().enumerate() {
        let at = format!("cutout.pieces[{index}]");
        let before = problems.len();
        let ink = checked(&piece.ink, t, &format!("{at}.ink"), problems);
        for (field, name) in [("fill", &piece.fill), ("edge", &piece.edge), ("shade", &piece.shade)] {
            if let Some(name) = name {
                checked(name, t, &format!("{at}.{field}"), problems);
            }
        }
        if !(0.5..=2.0).contains(&piece.scale) || piece.turn.abs() > 30.0 || piece.rise.abs() > 0.5 {
            problems.push(problem(
                at.clone(),
                "expected a scale from 0.5 to 2, a turn of at most 30 degrees and a rise of at most 0.5",
            ));
        }
        if problems.len() > before {
            continue;
        }
        // A letter without a scrap has to be read on every tile that has such titles.
        let mut ignored = Vec::new();
        let readable = if let Some(fill) = &piece.fill {
            let fill = au_contracts::home::Paint::Solid(fill.clone());
            paint(&fill, t, "", &mut ignored).readable(ink, t.background)
        } else {
            skin.looks
                .values()
                .filter(|look| look.cutout)
                .all(|look| paint(&look.fill, t, "", &mut ignored).readable(ink, t.background))
        };
        if !readable {
            problems.push(problem(format!("{at}.ink"), "ink on fill has contrast below 4.5:1"));
        }
    }
}
