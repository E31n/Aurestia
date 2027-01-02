//! Lobby skins. Import [SkinIo] for file access on the shared [Skin] document.
//! Use [open] for in-memory edits and [builtin_skins] on every platform.

mod art;
mod color;
mod files;
mod path;
mod resolve;
mod shape;

use au_contracts::home::{SkinBase, Variant};
use au_contracts::json::read_tolerant;
use serde_json::Value;

pub use au_contracts::home::Skin;
pub use au_contracts::json::Problem as SkinProblem;
pub use color::{DrawnPaint, DrawnStop};
pub use files::{
    PackedSkin, SkinIo, builtin_skins, bundled_presets, folder_of, load_theme_directory, packed_skins, readable_skins,
    show_skin, skin_files,
};
pub use resolve::{DrawnBadge, DrawnGauge, DrawnLayer, DrawnOrnament, DrawnStroke, DrawnTile, ResolvedSkin};
pub use shape::{DrawnCutout, DrawnPiece};

use crate::palette::BRAND_SEED;
use crate::tokens::{ResolvedMode, tokens};

#[derive(Clone, Debug, PartialEq)]
pub struct Opened {
    pub skin: Skin,
    pub notes: Vec<SkinProblem>,
    pub copy_on_edit: bool,
}

fn problem(path: impl Into<String>, message: impl Into<String>) -> SkinProblem {
    SkinProblem {
        path: path.into(),
        message: message.into(),
    }
}

fn variant_name(variant: Variant) -> String {
    serde_json::to_value(variant)
        .ok()
        .and_then(|name| name.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Read a skin without loading referenced files. Recoverable mistakes are in
/// [Opened::notes]. Unreadable text, unsafe file references and missing tile
/// definitions prevent installation even if other fields could be recovered.
pub fn open(doc: Value) -> Result<Opened, Vec<SkinProblem>> {
    read(doc, |_| Ok(true))
}

fn read(mut doc: Value, available: impl Fn(&str) -> std::io::Result<bool>) -> Result<Opened, Vec<SkinProblem>> {
    let mut notes = Vec::new();
    art::clean(&mut doc, &mut notes);
    let (skin, errors) = read_tolerant::<Skin>(doc);
    notes.extend(errors);
    let Some(mut skin) = skin else { return Err(notes) };
    let mut problems = Vec::new();
    if !skin.looks.contains_key(&Variant::Tile) {
        problems.push(problem("looks.tile", "a skin needs the tile look"));
    }
    check_colors(&skin, &mut problems);
    files::references(&mut skin, available, &mut problems, &mut notes);
    if !problems.is_empty() {
        problems.extend(notes);
        return Err(problems);
    }
    let copy_on_edit = !notes.is_empty() || skin.id.starts_with("aurestia.");
    Ok(Opened {
        skin,
        notes,
        copy_on_edit,
    })
}

fn check_colors(skin: &Skin, problems: &mut Vec<SkinProblem>) {
    let mode = match skin.base {
        SkinBase::Light => ResolvedMode::Light,
        _ => ResolvedMode::Dark,
    };
    let t = tokens(BRAND_SEED, mode, 0);
    let check_text = |prefix: &str, fill: &au_contracts::home::Paint, ink: &str, problems: &mut Vec<SkinProblem>| {
        let before = problems.len();
        let fill = color::paint(fill, &t, &format!("{prefix}.fill"), problems);
        let path = format!("{prefix}.ink");
        let ink = color::checked(ink, &t, &path, problems);
        if problems.len() == before && !fill.readable(ink, t.background) {
            problems.push(problem(path, "ink on fill has contrast below 4.5:1"));
        }
    };
    for (&variant, look) in &skin.looks {
        let prefix = format!("looks.{}", variant_name(variant));
        check_text(&prefix, &look.fill, &look.ink, problems);
        color::checked(&look.ink_muted, &t, &format!("{prefix}.inkMuted"), problems);
        if let Some(border) = &look.border {
            color::checked(&border.color, &t, &format!("{prefix}.border.color"), problems);
        }
    }
    check_text("badge", &skin.badge.fill, &skin.badge.ink, problems);
    color::checked(&skin.gauge.fill, &t, "gauge.fill", problems);
    color::checked(&skin.gauge.track, &t, "gauge.track", problems);
    shape::check(skin, &t, problems);
}
