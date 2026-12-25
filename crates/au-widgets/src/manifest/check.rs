//! Checks of the plain fields of a manifest: sizes, ids, versions, permissions.

use au_contracts::home::Size;
use au_contracts::json::Problem;
use au_contracts::widget::{Permission, WidgetOrigin};
use serde_json::Value;

use super::problem;

const TOKENS: &[&str] = &[
    "background",
    "surface",
    "surfaceRaised",
    "overlay",
    "scrim",
    "border",
    "borderStrong",
    "ink",
    "inkMuted",
    "inkSubtle",
    "accent",
    "accentInk",
    "accentSoft",
    "accentSoftInk",
    "positive",
    "warning",
    "danger",
    "focus",
    "selection",
    "lyricActive",
    "lyricIdle",
    "viz1",
    "viz2",
    "viz3",
    "veil",
    "sheet",
    "sheetStrong",
    "sheetEdge",
    "hover",
    "press",
];

/// Whether `id` belongs to a widget of this origin.
///
/// Built-in ids have no dot, own ids start with `user.`, and installed ids are reverse domain names and may be neither.
pub fn id_fits(origin: WidgetOrigin, id: &str) -> bool {
    if !valid_id(id) {
        return false;
    }
    match origin {
        WidgetOrigin::Builtin => !id.contains('.'),
        WidgetOrigin::Own => id.starts_with("user.") && id.len() > "user.".len(),
        WidgetOrigin::Installed => id.contains('.') && !id.starts_with("user."),
        _ => false,
    }
}

pub(crate) fn valid_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 64 || id.starts_with('.') || id.ends_with('.') {
        return false;
    }
    for part in id.split('.') {
        if part.is_empty() || part.len() > 63 {
            return false;
        }
        if part.starts_with('-') || part.ends_with('-') {
            return false;
        }
        if !part
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return false;
        }
    }
    true
}

pub(crate) fn valid_version(version: &str) -> bool {
    if version.is_empty() || version.len() > 32 {
        return false;
    }
    if !version
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
    {
        return false;
    }
    let core = version.split(|c| c == '-' || c == '+').next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    for part in parts {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
        if part.len() > 1 && part.starts_with('0') {
            return false;
        }
    }
    true
}

pub(crate) fn size(value: Option<&Value>, problems: &mut Vec<Problem>) -> (Option<Size>, Option<Size>, Option<Size>) {
    let Some(fields) = value.and_then(Value::as_object) else {
        if value.is_some() {
            problems.push(problem("size", "size must be an object with min, default and max"));
        } else {
            problems.push(problem("size", "size is missing"));
        }
        return (None, None, None);
    };
    let min = read_size(fields.get("min"), "size.min", problems);
    let default = read_size(fields.get("default"), "size.default", problems);
    let max = read_size(fields.get("max"), "size.max", problems);
    if let (Some(min), Some(default), Some(max)) = (min, default, max)
        && (min.w > default.w || default.w > max.w || min.h > default.h || default.h > max.h)
    {
        problems.push(problem("size", "size must grow from min to default to max"));
    }
    (min, default, max)
}

fn read_size(value: Option<&Value>, path: &str, problems: &mut Vec<Problem>) -> Option<Size> {
    let Some(value) = value else {
        problems.push(problem(path, format!("{path} is missing")));
        return None;
    };
    let Some(items) = value.as_array() else {
        problems.push(problem(path, "a size is two numbers, width and height"));
        return None;
    };
    if items.len() != 2 {
        problems.push(problem(path, "a size is two numbers, width and height"));
        return None;
    }
    let Some(w) = items.first().and_then(Value::as_f64) else {
        problems.push(problem(path, "a size is two numbers, width and height"));
        return None;
    };
    let Some(h) = items.get(1).and_then(Value::as_f64) else {
        problems.push(problem(path, "a size is two numbers, width and height"));
        return None;
    };
    let w = w as f32;
    let h = h as f32;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        problems.push(problem(path, "a size must be two positive numbers"));
        return None;
    }
    Some(Size { w, h })
}

pub(crate) fn uses(value: Option<&Value>, script: bool, problems: &mut Vec<Problem>) -> Vec<Permission> {
    let Some(value) = value else {
        return Vec::new();
    };
    let Some(list) = value.as_array() else {
        problems.push(problem("uses", "uses must be a list of permissions"));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let Some(text) = item.as_str() else {
            problems.push(problem(format!("uses[{index}]"), "a permission is a string"));
            continue;
        };
        match permission(text, script) {
            Ok(granted) => out.push(granted),
            Err(message) => problems.push(problem(format!("uses[{index}]"), message)),
        }
    }
    out
}

fn permission(text: &str, script: bool) -> Result<Permission, String> {
    if text == "storage" {
        return Ok(Permission::from(text.to_string()));
    }
    if let Some(area) = text.strip_prefix("do:") {
        if matches!(area, "playback" | "queue" | "library" | "sound" | "app") {
            return Ok(Permission::from(text.to_string()));
        }
        return Err(format!("`{text}` is not an action area a widget may ask for"));
    }
    if let Some(host) = text.strip_prefix("net:") {
        if !script {
            return Err("only a script widget may ask for a network host".into());
        }
        if !valid_net_host(host) {
            return Err(format!("`{text}` is not a public host name without a port"));
        }
        return Ok(Permission::from(format!("net:{}", host.to_ascii_lowercase())));
    }
    if matches!(
        text,
        "playing" | "queue" | "lyrics" | "library" | "stats" | "sources" | "downloads" | "sound"
    ) {
        return Ok(Permission::from(text.to_string()));
    }
    Err(format!("`{text}` is not a permission a widget may ask for"))
}

fn valid_net_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || !host.is_ascii() {
        return false;
    }
    if host
        .bytes()
        .any(|byte| matches!(byte, b':' | b'/' | b'@' | b'*' | b' ' | b'\\' | b'?' | b'#'))
    {
        return false;
    }
    let host = host.to_ascii_lowercase();
    if let Ok(address) = host.parse::<std::net::IpAddr>() {
        return au_net::http::is_public_ip(address);
    }
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".localdomain")
        || host.ends_with(".home.arpa")
    {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label.starts_with('-') || label.ends_with('-') {
            return false;
        }
        if !label
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            return false;
        }
    }
    let last = labels.last().copied().unwrap_or("");
    last.len() >= 2 && last.bytes().all(|byte| byte.is_ascii_lowercase())
}

pub(crate) fn valid_color(text: &str) -> bool {
    if let Some(hex) = text.strip_prefix('#') {
        return matches!(hex.len(), 6 | 8) && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    }
    TOKENS.contains(&text)
}

pub(crate) fn script_name_ok(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 || !name.ends_with(".js") {
        return false;
    }
    if name.contains('/') || name.contains('\\') || name.contains(':') {
        return false;
    }
    if name.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if name == "." || name == ".." || name.ends_with('.') {
        return false;
    }
    if name
        .bytes()
        .any(|byte| matches!(byte, b'<' | b'>' | b'"' | b'|' | b'?' | b'*'))
    {
        return false;
    }
    !is_device_name(name)
}

pub(crate) fn is_device_name(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(rest) = upper.strip_prefix(prefix)
            && rest.len() == 1
            && rest.bytes().all(|byte| (b'1'..=b'9').contains(&byte))
        {
            return true;
        }
    }
    false
}
