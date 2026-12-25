//! What a widget reads, so the host knows when it has to run again.

use std::collections::BTreeSet;

use serde_json::Value;

use super::expr::{Condition, Operand, Template};

/// Topics and data lists the view reads. Local names (`item`, `index`), `config`, `size` and `live` are not topics.
pub(crate) fn uses(manifest: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if let Some(view) = manifest.get("view") {
        visit(view, &mut found, 0);
    }
    if let Some(views) = manifest.get("views").and_then(Value::as_array) {
        for version in views.iter().take(16) {
            if let Some(view) = version.get("view") {
                visit(view, &mut found, 0);
            }
        }
    }
    if let Some(data) = manifest.get("data") {
        visit(data, &mut found, 0);
    }
    found
}

fn visit(value: &Value, found: &mut BTreeSet<String>, depth: usize) {
    if depth > 32 {
        return;
    }
    match value {
        Value::String(text) => {
            if let Ok(template) = Template::parse(text) {
                collect_template(&template, found);
            }
        }
        Value::Array(list) => {
            for entry in list.iter().take(1000) {
                visit(entry, found, depth + 1);
            }
        }
        Value::Object(fields) => {
            for (key, entry) in fields.iter().take(1000) {
                if key == "if"
                    && let Some(text) = entry.as_str()
                    && let Ok(condition) = Condition::parse(text)
                {
                    collect_path(condition.left.as_str(), found);
                    if let Some(Operand::Path(path)) = condition.right.as_ref() {
                        collect_path(path.as_str(), found);
                    }
                } else {
                    visit(entry, found, depth + 1);
                }
            }
        }
        _ => {}
    }
}

fn collect_template(template: &Template, found: &mut BTreeSet<String>) {
    for slot in template.slots() {
        collect_path(slot.path.as_str(), found);
    }
}

fn collect_path(path: &str, found: &mut BTreeSet<String>) {
    let first = path.split('.').next().unwrap_or("");
    if first.is_empty() || matches!(first, "item" | "index" | "config" | "size" | "live") {
        return;
    }
    found.insert(first.to_string());
}
