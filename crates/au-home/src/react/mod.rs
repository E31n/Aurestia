//! A picture's reactions. Keep one stage per picture and reset it when its document changes.

mod press;

use au_contracts::home::{ArtRef, Point, Reaction, Rect, Trigger};

pub use press::Press;

/// Desktop skin packs keep the still in hero.art. The playing, paused,
/// tap and hold reactions reference the same local skeleton file. Its
/// sibling atlas and pages are resolved by the scene's skeleton player.
pub fn spine_path(clip: &ArtRef) -> Option<&str> {
    let ArtRef::File { path } = clip else { return None };
    let ext = std::path::Path::new(path).extension()?;
    (ext.eq_ignore_ascii_case("skel") || ext.eq_ignore_ascii_case("json")).then_some(path)
}

fn inside(p: Point) -> bool {
    (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y)
}

/// Use the full drawn rectangle after scaling and parallax, before clipping to the viewport.
/// A miss must not be dispatched as a keyboard tap.
pub fn picture_point(bounds: Rect, flip: bool, touch: Point) -> Option<Point> {
    if bounds.w <= 0.0 || bounds.h <= 0.0 {
        return None;
    }
    let x = (touch.x - bounds.x) / bounds.w;
    let p = Point {
        x: if flip { 1.0 - x } else { x },
        y: (touch.y - bounds.y) / bounds.h,
    };
    inside(p).then_some(p)
}

/// Coordinates are in the original picture. Keyboard and automatic events have no location.
/// Ties go to the first entry in document order, with unspotted entries considered last.
pub fn pick(reactions: &[Reaction], when: Trigger, at: Option<Point>) -> Option<usize> {
    if at.is_some_and(|p| !inside(p)) {
        return None;
    }
    reactions
        .iter()
        .enumerate()
        .filter(|(_, reaction)| reaction.when == when)
        .filter_map(|(index, reaction)| {
            let Some(r) = reaction.spot else {
                return Some((index, f32::INFINITY));
            };
            let p = at?;
            (r.w > 0.0 && r.h > 0.0 && (r.x..=r.x + r.w).contains(&p.x) && (r.y..=r.y + r.h).contains(&p.y))
                .then_some((index, r.w * r.h))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// The same reaction can be triggered again before its previous load completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cue {
    pub index: usize,
    serial: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    Loop,
    Once(Cue),
    Lasting(Cue),
}

#[derive(Default)]
pub struct Stage {
    serial: u64,
    once: Option<Cue>,
    lasting: Option<Cue>,
}

impl Stage {
    /// Dispatch the returned reaction immediately, even when the clip is loading or motion is reduced.
    /// Send Playing and Paused on state changes, including when there is no matching entry.
    pub fn fire<'a>(&mut self, reactions: &'a [Reaction], when: Trigger, at: Option<Point>) -> Option<&'a Reaction> {
        let index = pick(reactions, when, at);
        let clip = index.filter(|&i| reactions[i].clip.is_some()).map(|index| {
            self.serial = self.serial.wrapping_add(1);
            Cue {
                index,
                serial: self.serial,
            }
        });
        match when {
            Trigger::Playing | Trigger::Paused => self.lasting = clip,
            Trigger::Tap | Trigger::Double | Trigger::Hold if index.is_some() => self.once = clip,
            _ if clip.is_some() => self.once = clip,
            _ => {}
        }
        index.map(|i| &reactions[i])
    }

    pub fn showing(&self) -> Showing {
        if let Some(cue) = self.once {
            Showing::Once(cue)
        } else if let Some(cue) = self.lasting {
            Showing::Lasting(cue)
        } else {
            Showing::Loop
        }
    }

    /// What plays after the current one-shot.
    pub fn lasting(&self) -> Option<Cue> {
        self.lasting
    }

    /// A one-shot ended, or either kind of clip failed. Ignore completions for replaced clips.
    pub fn finish(&mut self, cue: Cue) {
        if self.once == Some(cue) {
            self.once = None;
        }
        if self.lasting == Some(cue) {
            self.lasting = None;
        }
    }
}
