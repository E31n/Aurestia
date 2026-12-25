//! Small rules shared by installing: ids, grants and the info of a widget.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Size;
use au_contracts::ids::WidgetId;
use au_contracts::json::Problem;
use au_contracts::widget::{Permission, WidgetInfo, WidgetKind, WidgetOrigin, WidgetState};
use serde_json::{Map, Value};

use crate::builtin;
use crate::manifest;

pub(super) fn own_id(explicit: Option<&str>, fields: &Map<String, Value>) -> Result<String, CoreError> {
    if let Some(id) = explicit {
        if !manifest::id_fits(WidgetOrigin::Own, id) {
            return Err(invalid("an own widget id starts with `user.`"));
        }
        return Ok(id.to_string());
    }
    if let Some(id) = fields.get("id").and_then(Value::as_str) {
        if manifest::id_fits(WidgetOrigin::Own, id) {
            return Ok(id.to_string());
        }
        if manifest::id_fits(WidgetOrigin::Builtin, id) {
            return Ok(format!("user.{id}"));
        }
        return Err(invalid("an own widget id starts with `user.`"));
    }
    let name = fields.get("name").and_then(Value::as_str).unwrap_or("widget");
    let slug = own_slug(name);
    if slug.is_empty() {
        return Err(invalid("the widget needs a name for its id"));
    }
    Ok(format!("user.{slug}"))
}

fn own_slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    if out.len() > 48 {
        out.truncate(48);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

pub(super) fn wants(uses: &[Permission]) -> Vec<Permission> {
    let mut out = Vec::new();
    for permission in uses {
        if !out.contains(permission) {
            out.push(permission.clone());
        }
    }
    out
}

pub(super) fn filtered(wants: &[Permission], grants: &[Permission]) -> Vec<Permission> {
    wants
        .iter()
        .filter(|permission| grants.contains(permission))
        .cloned()
        .collect()
}

pub(super) fn builtin_info(item: &builtin::Builtin) -> WidgetInfo {
    match item.manifest() {
        Ok(manifest) => {
            let grants = wants(&manifest.uses);
            manifest.info(WidgetOrigin::Builtin, grants)
        }
        Err(problems) => broken_info(
            item.id,
            WidgetOrigin::Builtin,
            String::new(),
            Vec::new(),
            join_problems(&problems),
        ),
    }
}

fn broken_info(id: &str, origin: WidgetOrigin, author: String, grants: Vec<Permission>, reason: String) -> WidgetInfo {
    WidgetInfo {
        id: WidgetId(id.to_string()),
        name: String::new(),
        version: String::new(),
        author,
        kind: WidgetKind::Blocks,
        origin,
        grants,
        min: Size::default(),
        default: Size::default(),
        max: Size::default(),
        settings: Vec::new(),
        emblem: None,
        state: WidgetState::Broken { reason },
    }
}

pub(super) fn join_problems(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|problem| {
            if problem.path.is_empty() {
                problem.message.clone()
            } else {
                format!("{}: {}", problem.path, problem.message)
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub(super) fn problems_error(problems: Vec<Problem>) -> CoreError {
    invalid(format!(
        "the widget manifest has problems: {}",
        join_problems(&problems)
    ))
}

pub(super) fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

pub(super) fn unsupported(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::Unsupported, message)
}
