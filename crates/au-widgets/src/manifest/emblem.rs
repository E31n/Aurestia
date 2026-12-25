//! Emblems of a widget: the same layers and limits as those of a skin.

use au_contracts::home::Emblem;
use au_contracts::json::Problem;
use serde_json::Value;

use super::check::valid_color;
use super::problem;

const MAX_LAYERS: usize = 16;
const MAX_PATH_BYTES: usize = 4096;
const MAX_DASH: usize = 8;
const MOTIONS: &[&str] = &["still", "spin", "swing", "slideX", "slideY", "blink", "kick"];
const LAYER_FIELDS: &[&str] = &[
    "path", "color", "line", "dash", "opacity", "motion", "beats", "by", "pivot",
];

pub(crate) fn parse(value: &Value, problems: &mut Vec<Problem>) -> Option<Emblem> {
    let before = problems.len();
    let Some(fields) = value.as_object() else {
        problems.push(problem("emblem", "an emblem must be an object"));
        return None;
    };
    for key in fields.keys() {
        if key != "layers" {
            problems.push(problem(format!("emblem.{key}"), "an emblem has only `layers`"));
        }
    }
    match fields.get("layers") {
        None => {}
        Some(Value::Array(layers)) => {
            if layers.len() > MAX_LAYERS {
                problems.push(problem(
                    "emblem.layers",
                    format!("an emblem has at most {MAX_LAYERS} layers"),
                ));
            }
            for (index, layer) in layers.iter().enumerate() {
                check_layer(layer, &format!("emblem.layers[{index}]"), problems);
            }
        }
        Some(_) => problems.push(problem("emblem.layers", "layers must be a list")),
    }
    if problems.len() != before {
        return None;
    }
    match serde_json::from_value::<Emblem>(value.clone()) {
        Ok(emblem) => Some(emblem),
        Err(error) => {
            problems.push(problem("emblem", format!("this emblem could not be read: {error}")));
            None
        }
    }
}

fn check_layer(value: &Value, path: &str, problems: &mut Vec<Problem>) {
    let Some(fields) = value.as_object() else {
        problems.push(problem(path, "a layer must be an object"));
        return;
    };
    for key in fields.keys() {
        if !LAYER_FIELDS.contains(&key.as_str()) {
            problems.push(problem(format!("{path}.{key}"), "unknown layer field"));
        }
    }
    match fields.get("path") {
        Some(Value::String(data)) if !data.is_empty() && data.len() <= MAX_PATH_BYTES => {}
        Some(Value::String(_)) => problems.push(problem(
            format!("{path}.path"),
            format!("a layer path is 1 to {MAX_PATH_BYTES} bytes"),
        )),
        Some(_) => problems.push(problem(format!("{path}.path"), "a layer path must be text")),
        None => problems.push(problem(format!("{path}.path"), "a layer needs a path")),
    }
    if let Some(color) = fields.get("color")
        && !color.as_str().is_some_and(valid_color)
    {
        problems.push(problem(
            format!("{path}.color"),
            "a layer colour is a token or #RRGGBB or #RRGGBBAA",
        ));
    }
    if let Some(line) = fields.get("line")
        && !line.is_null()
        && !line.as_f64().is_some_and(|number| number.is_finite() && number >= 0.0)
    {
        problems.push(problem(format!("{path}.line"), "line is a width of 0 or more"));
    }
    match fields.get("opacity") {
        None => {}
        Some(value) => {
            if !value.as_f64().is_some_and(|number| (0.0..=1.0).contains(&number)) {
                problems.push(problem(format!("{path}.opacity"), "opacity is between 0 and 1"));
            }
        }
    }
    if let Some(motion) = fields.get("motion")
        && !motion.as_str().is_some_and(|text| MOTIONS.contains(&text))
    {
        problems.push(problem(
            format!("{path}.motion"),
            "a layer motion is still, spin, swing, slideX, slideY, blink or kick",
        ));
    }
    match fields.get("beats") {
        None => {}
        Some(value) => {
            if !value.as_f64().is_some_and(|number| (0.25..=64.0).contains(&number)) {
                problems.push(problem(format!("{path}.beats"), "beats is between 0.25 and 64"));
            }
        }
    }
    if let Some(by) = fields.get("by")
        && !by.as_f64().is_some_and(|number| number.is_finite())
    {
        problems.push(problem(format!("{path}.by"), "by must be a finite number"));
    }
    match fields.get("dash") {
        None => {}
        Some(Value::Array(dashes)) => {
            if dashes.len() > MAX_DASH {
                problems.push(problem(
                    format!("{path}.dash"),
                    format!("a dash has at most {MAX_DASH} lengths"),
                ));
            }
            for length in dashes {
                if !length.as_f64().is_some_and(|number| number.is_finite() && number > 0.0) {
                    problems.push(problem(
                        format!("{path}.dash"),
                        "every dash length must be above 0",
                    ));
                }
            }
        }
        Some(_) => problems.push(problem(format!("{path}.dash"), "dash must be a list of numbers")),
    }
    if let Some(pivot) = fields.get("pivot") {
        match pivot.as_array() {
            Some(items)
                if items.len() == 2
                    && items
                        .iter()
                        .all(|item| item.as_f64().is_some_and(|n| (0.0..=100.0).contains(&n))) => {}
            _ => problems.push(problem(
                format!("{path}.pivot"),
                "pivot is two numbers from 0 to 100",
            )),
        }
    }
}
