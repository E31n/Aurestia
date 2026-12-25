//! Filter indivisible layers before recovering the rest of the document. Otherwise
//! a malformed field could turn into a default and leave a different shape on screen.

use au_contracts::home::{Layer, Ornament};
use au_contracts::json::read_tolerant;
use serde_json::Value;

use super::{SkinProblem, color, path, problem};

pub(super) const EMBLEM_LIMIT: usize = 16;

pub(super) fn clean(doc: &mut Value, notes: &mut Vec<SkinProblem>) {
    if let Some(emblems) = doc.get_mut("emblems").and_then(Value::as_object_mut) {
        emblems.retain(|widget, emblem| {
            let mut remaining = EMBLEM_LIMIT;
            // A skin says with an empty list that it wants no emblem there.
            emblem.as_object().is_some_and(|emblem| {
                emblem
                    .get("layers")
                    .is_none_or(|layers| layers.as_array().is_some_and(Vec::is_empty))
            }) || clean_layers(emblem, &format!("emblems.{widget}"), &mut remaining, notes)
        });
    }
    if let Some(groups) = doc.get_mut("ornaments").and_then(Value::as_object_mut) {
        for (variant, group) in groups {
            let Some(items) = group.as_array_mut() else { continue };
            let mut remaining = 24;
            let mut kept = Vec::new();
            for (i, mut item) in items.drain(..).enumerate() {
                let at = format!("ornaments.{variant}[{i}]");
                if kept.len() == 8 {
                    notes.push(problem(at, "at most 8 ornaments per variant"));
                    continue;
                }
                // Only a drawable ornament spends part of the variant's layer budget.
                let mut budget = remaining;
                if !clean_layers(&mut item, &at, &mut budget, notes) {
                    continue;
                }
                let (ornament, errors) = read_tolerant::<Ornament>(item.clone());
                if !errors.is_empty() {
                    append_notes(&at, errors, notes);
                    continue;
                }
                if let Some(ornament) = ornament {
                    if ornament.size.w <= 0.0 || ornament.size.h <= 0.0 {
                        notes.push(problem(format!("{at}.size"), "expected a positive width and height"));
                        continue;
                    }
                    kept.push(item);
                    remaining = budget;
                }
            }
            *items = kept;
        }
    }
}

fn clean_layers(item: &mut Value, at: &str, remaining: &mut usize, notes: &mut Vec<SkinProblem>) -> bool {
    let Some(layers) = item.get_mut("layers").and_then(Value::as_array_mut) else {
        notes.push(problem(format!("{at}.layers"), "expected a list of layers"));
        return false;
    };
    if layers.is_empty() {
        notes.push(problem(format!("{at}.layers"), "expected at least one layer"));
        return false;
    }
    let mut kept = Vec::new();
    for (i, raw) in layers.drain(..).enumerate() {
        let prefix = format!("{at}.layers[{i}]");
        if *remaining == 0 {
            notes.push(problem(prefix, "too many layers"));
            continue;
        }
        let (layer, errors) = read_tolerant::<Layer>(raw.clone());
        if !errors.is_empty() {
            append_notes(&prefix, errors, notes);
        } else if let Some(layer) = layer {
            let before = notes.len();
            for (field, message) in issues(&layer) {
                notes.push(problem(format!("{prefix}.{field}"), message));
            }
            if notes.len() == before {
                kept.push(raw);
                *remaining -= 1;
            }
        }
    }
    *layers = kept;
    !layers.is_empty()
}

fn append_notes(prefix: &str, errors: Vec<SkinProblem>, notes: &mut Vec<SkinProblem>) {
    for mut error in errors {
        error.path = match error.path.as_str() {
            "." | "" => prefix.to_owned(),
            field => format!("{prefix}.{field}"),
        };
        notes.push(error);
    }
}

pub(super) fn issues(layer: &Layer) -> impl Iterator<Item = (&'static str, &'static str)> {
    [
        (
            !path::valid(&layer.path),
            "path",
            "expected SVG path data of at most 4096 bytes",
        ),
        (
            layer.dash.len() > 8 || layer.dash.iter().any(|n| !n.is_finite() || *n <= 0.0),
            "dash",
            "expected at most 8 positive dash lengths",
        ),
        (
            !(0.25..=64.0).contains(&layer.beats),
            "beats",
            "expected 0.25 to 64 beats",
        ),
        (
            !(0.0..=1.0).contains(&layer.opacity),
            "opacity",
            "expected opacity from 0 to 1",
        ),
        (
            layer.line.is_some_and(|n| !n.is_finite() || n <= 0.0),
            "line",
            "expected a positive line width",
        ),
        (!color::known(&layer.color), "color", "unknown colour"),
    ]
    .into_iter()
    .filter_map(|(invalid, field, message)| invalid.then_some((field, message)))
}
