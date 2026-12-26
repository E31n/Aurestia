//! Reading and checking a lobby.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{
    Action, Hero, HomeDoc, Layout, LayoutKind, Point, Reaction, Rect, Scene, Tile, TileActions, Trigger,
};
use au_contracts::json::{Problem, read_tolerant};
use serde_json::Value;

const MIN_TILE_W: f32 = 6.0;
const MIN_TILE_H: f32 = 5.0;
/// Feet may stand below the window, so that a character is cut off at the waist.
pub const MAX_FEET: f32 = 1.8;
const MAX_REACTIONS: usize = 24;
const MAX_SAY: usize = 120;

/// The actions `plan/contracts/07-widgets.md` names. Any other name is kept, but does nothing.
const KNOWN_ACTIONS: &[&str] = &[
    "playback.toggle",
    "playback.play",
    "playback.pause",
    "playback.next",
    "playback.previous",
    "playback.stop",
    "playback.seek",
    "playback.volume",
    "playback.speed",
    "playback.pitch",
    "queue.play",
    "queue.playNext",
    "queue.add",
    "queue.jump",
    "queue.switch",
    "queue.shuffle",
    "queue.repeat",
    "track.like",
    "track.rate",
    "track.bookmark",
    "playlist.add",
    "downloads.add",
    "sources.rescan",
    "sound.eq",
    "sound.output",
    "sound.ambient",
    "sound.sleep",
    "sound.crossfade",
    "lyrics.translate",
    "lyrics.layer",
    "home.preset",
    "home.hideTiles",
    "theme.mode",
    "app.open",
    "app.command",
    "web.open",
];

/// A document read from JSON, with what this app had to leave out or fix.
#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub doc: HomeDoc,
    pub notes: Vec<Problem>,
    /// Built in or newer, or a part was left out. The first change must make a copy.
    pub copy_on_edit: bool,
}

/// A document after checking its fields, with what was changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    pub doc: HomeDoc,
    pub notes: Vec<Problem>,
}

/// Reads a lobby as far as this app understands it, then fixes what it can.
pub fn open(value: Value) -> Result<Opened, CoreError> {
    let (doc, mut notes) = read_tolerant::<HomeDoc>(value);
    let mut doc = doc.ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "the document is not a readable lobby"))?;
    let newer = doc.schema > HomeDoc::SCHEMA;
    migrate(&mut doc);
    let fixed = validate(&doc);
    notes.extend(fixed.notes);
    let copy_on_edit = newer || !notes.is_empty();
    Ok(Opened {
        doc: fixed.doc,
        notes,
        copy_on_edit,
    })
}

/// Only schema 1 exists so far. Later schema migrations bring older documents forward here, before `validate`.
fn migrate(_doc: &mut HomeDoc) {}

/// Clamps everything that has a range and names every change. The input is left as it was.
pub fn validate(doc: &HomeDoc) -> Fixed {
    let mut fixed = doc.clone();
    let mut notes = Vec::new();
    if fixed.schema < 1 {
        fixed.schema = 1;
        note(&mut notes, "schema", "a schema below 1 is read as 1");
    }
    check_scene(&mut fixed.scene, &mut notes);
    if let Some(hero) = fixed.hero.as_mut() {
        check_hero(hero, &mut notes);
    }
    check_layout(
        &mut fixed.layouts.landscape,
        LayoutKind::Landscape,
        "layouts.landscape",
        &mut notes,
    );
    check_layout(
        &mut fixed.layouts.portrait,
        LayoutKind::Portrait,
        "layouts.portrait",
        &mut notes,
    );
    Fixed { doc: fixed, notes }
}

pub(crate) fn canvas(kind: LayoutKind) -> (f32, f32) {
    match kind {
        LayoutKind::Portrait => (90.0, 160.0),
        _ => (160.0, 90.0),
    }
}

fn note(notes: &mut Vec<Problem>, path: impl Into<String>, message: impl Into<String>) {
    notes.push(Problem {
        path: path.into(),
        message: message.into(),
    });
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn check_scene(scene: &mut Scene, notes: &mut Vec<Problem>) {
    clamp_unit_point(&mut scene.focal, "scene.focal", "the focal point", notes);
    check_reactions(&mut scene.reactions, "scene.reactions", notes);
}

fn check_hero(hero: &mut Hero, notes: &mut Vec<Problem>) {
    let feet = Point {
        x: finite_or(hero.anchor.x, 0.5).clamp(0.0, 1.0),
        y: finite_or(hero.anchor.y, 1.0).clamp(0.0, MAX_FEET),
    };
    if feet != hero.anchor {
        hero.anchor = feet;
        note(notes, "hero.anchor", "the hero anchor was moved back to the window");
    }
    check_reactions(&mut hero.reactions, "hero.reactions", notes);
}

fn clamp_unit_point(point: &mut Point, path: &str, what: &str, notes: &mut Vec<Problem>) {
    let x = finite_or(point.x, 0.0).clamp(0.0, 1.0);
    let y = finite_or(point.y, 0.0).clamp(0.0, 1.0);
    if x != point.x || y != point.y {
        *point = Point { x, y };
        note(notes, path, format!("{what} was clamped between 0 and 1"));
    }
}

fn check_reactions(reactions: &mut Vec<Reaction>, base: &str, notes: &mut Vec<Problem>) {
    if reactions.len() > MAX_REACTIONS {
        reactions.truncate(MAX_REACTIONS);
        note(
            notes,
            base,
            format!("only the first {MAX_REACTIONS} reactions are kept"),
        );
    }
    for (index, reaction) in reactions.iter_mut().enumerate() {
        let path = format!("{base}[{index}]");
        if let Some(spot) = reaction.spot {
            let clamped = clamp_spot(spot);
            if clamped != spot {
                reaction.spot = Some(clamped);
                note(notes, format!("{path}.spot"), "the spot was clamped inside the picture");
            }
        }
        if let Some(say) = reaction.say.as_mut()
            && say.chars().count() > MAX_SAY
        {
            let cut: String = say.chars().take(MAX_SAY).collect();
            *say = cut;
            note(
                notes,
                format!("{path}.say"),
                format!("the line of text was cut to {MAX_SAY} characters"),
            );
        }
        let allowed = matches!(reaction.when, Trigger::Tap | Trigger::Double | Trigger::Hold);
        if reaction.action.is_some() && !allowed {
            reaction.action = None;
            note(
                notes,
                format!("{path}.action"),
                "an action only runs on tap, double or hold; left out",
            );
        } else if let Some(action) = reaction.action.as_ref() {
            check_action(action, &format!("{path}.action"), notes);
        }
    }
}

fn clamp_spot(rect: Rect) -> Rect {
    let w = finite_or(rect.w, 0.0).clamp(0.0, 1.0);
    let h = finite_or(rect.h, 0.0).clamp(0.0, 1.0);
    let x = finite_or(rect.x, 0.0).clamp(0.0, 1.0);
    let y = finite_or(rect.y, 0.0).clamp(0.0, 1.0);
    Rect {
        x,
        y,
        w: w.min(1.0 - x),
        h: h.min(1.0 - y),
    }
}

fn check_layout(layout: &mut Layout, kind: LayoutKind, base: &str, notes: &mut Vec<Problem>) {
    for (index, tile) in layout.tiles.iter_mut().enumerate() {
        let path = format!("{base}.tiles[{index}]");
        check_tile_rect(tile, kind, &path, notes);
        check_tile_style(tile, &path, notes);
        check_actions(&tile.actions, &path, notes);
    }
}

fn check_tile_rect(tile: &mut Tile, kind: LayoutKind, path: &str, notes: &mut Vec<Problem>) {
    let clamped = clamp_tile_rect(tile.rect, kind);
    if clamped != tile.rect {
        tile.rect = clamped;
        note(
            notes,
            format!("{path}.rect"),
            format!("the rectangle was clamped inside the canvas, at least {MIN_TILE_W} × {MIN_TILE_H} units"),
        );
    }
}

fn clamp_tile_rect(rect: Rect, kind: LayoutKind) -> Rect {
    let (cw, ch) = canvas(kind);
    let w = finite_or(rect.w, MIN_TILE_W).clamp(MIN_TILE_W, cw);
    let h = finite_or(rect.h, MIN_TILE_H).clamp(MIN_TILE_H, ch);
    let x = finite_or(rect.x, 0.0).clamp(0.0, cw - w);
    let y = finite_or(rect.y, 0.0).clamp(0.0, ch - h);
    Rect { x, y, w, h }
}

fn check_tile_style(tile: &mut Tile, path: &str, notes: &mut Vec<Problem>) {
    check_style_value(
        &mut tile.style.opacity,
        0.1,
        1.0,
        format!("{path}.style.opacity"),
        "opacity",
        notes,
    );
    check_style_value(
        &mut tile.style.text_scale,
        0.5,
        3.0,
        format!("{path}.style.textScale"),
        "text scale",
        notes,
    );
    check_style_value(
        &mut tile.style.corner_size,
        0.0,
        20.0,
        format!("{path}.style.cornerSize"),
        "corner size",
        notes,
    );
    check_style_value(
        &mut tile.style.pad,
        0.0,
        10.0,
        format!("{path}.style.pad"),
        "padding",
        notes,
    );
    check_lean(&mut tile.style.lean, path, notes);
}

/// Further than this a card would lie on its neighbours.
const LEAN: f32 = 8.0;

fn check_lean(lean: &mut Option<[Point; 4]>, path: &str, notes: &mut Vec<Problem>) {
    let Some(corners) = lean else { return };
    let fixed = corners.map(|corner| Point {
        x: finite_or(corner.x, 0.0).clamp(-LEAN, LEAN),
        y: finite_or(corner.y, 0.0).clamp(-LEAN, LEAN),
    });
    if fixed != *corners {
        *corners = fixed;
        note(
            notes,
            format!("{path}.style.lean"),
            format!("a corner was moved by more than {LEAN} units; clamped"),
        );
    }
}

fn check_style_value(field: &mut Option<f32>, low: f32, high: f32, path: String, name: &str, notes: &mut Vec<Problem>) {
    let Some(value) = *field else { return };
    let fixed = finite_or(value, low).clamp(low, high);
    if fixed != value {
        *field = Some(fixed);
        note(notes, path, format!("{name} was outside {low} to {high}; clamped"));
    }
}

fn check_actions(actions: &TileActions, base: &str, notes: &mut Vec<Problem>) {
    let slots = [
        ("tap", &actions.tap),
        ("double", &actions.double),
        ("hold", &actions.hold),
        ("scrollUp", &actions.scroll_up),
        ("scrollDown", &actions.scroll_down),
    ];
    for (name, slot) in slots {
        if let Some(action) = slot {
            check_action(action, &format!("{base}.actions.{name}"), notes);
        }
    }
}

fn check_action(action: &Action, path: &str, notes: &mut Vec<Problem>) {
    if !KNOWN_ACTIONS.contains(&action.name.as_str()) {
        note(
            notes,
            path,
            format!("unknown action `{}`; kept, but does nothing", action.name),
        );
    }
}
