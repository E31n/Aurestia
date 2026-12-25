//! Read just the inert skin and widget data needed to review a pack. The widget host
//! remains responsible for checking blocks and scripts before mounting any widget.

use std::collections::BTreeSet;

use au_contracts::home::{Emblem, Size, Skin, Variant};
use au_contracts::ids::WidgetId;
use au_contracts::widget::{Permission, SettingField, WidgetInfo, WidgetKind, WidgetOrigin, WidgetReview, WidgetState};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Folder, PackError, Policy, Stage, archive, hex};

#[derive(Deserialize)]
struct Widget {
    id: String,
    name: String,
    author: String,
    version: String,
    size: Sizes,
    main: Option<String>,
    #[serde(default)]
    uses: Vec<Permission>,
    #[serde(default)]
    settings: Vec<SettingField>,
    emblem: Option<Emblem>,
}

#[derive(Deserialize)]
struct Sizes {
    min: Size,
    default: Size,
    max: Size,
}

impl Stage {
    pub(super) fn contents(&mut self, policy: Policy<'_>) -> Result<(), PackError> {
        let mut widgets = BTreeSet::new();
        let mut has_skin = false;
        for name in self.files.keys() {
            if name.starts_with("skin/") {
                has_skin = true;
            } else if let Some(rest) = name.strip_prefix("widgets/") {
                let (id, _) = rest.split_once('/').ok_or(PackError::InvalidWidget)?;
                if !id.contains('.') {
                    return Err(PackError::Builtin);
                }
                widgets.insert(id.to_owned());
            } else if !name.starts_with("media/") && name != "pack.json" && name != "preview.webp" {
                return Err(PackError::InvalidManifest);
            }
        }
        if has_skin {
            let raw = self.files.get("skin/skin.json").ok_or(PackError::InvalidSkin)?;
            let skin: Skin = serde_json::from_slice(raw).map_err(|_| PackError::InvalidSkin)?;
            if skin.id.to_ascii_lowercase().starts_with("aurestia.") {
                return Err(PackError::Builtin);
            }
            archive::path(&skin.id)?;
            if skin.id.contains('/') || skin.id != self.doc.skin.id || !skin.looks.contains_key(&Variant::Tile) {
                return Err(PackError::InvalidSkin);
            }
            check_skin(&skin, &self.files)?;
            self.skin = Some(skin);
            self.review.has_skin = true;
        }
        for id in widgets {
            let widget = self.widget(&id, policy)?;
            self.review.art_hosts.extend_from_slice(&widget.art_hosts);
            self.review.widgets.push(widget);
        }
        Ok(())
    }

    fn widget(&mut self, id: &str, policy: Policy<'_>) -> Result<WidgetReview, PackError> {
        let prefix = format!("widgets/{id}/");
        let digest = folder_hash(&self.files, &prefix)?;
        let path = format!("{prefix}widget.json");
        let bytes = self.files.get(&path).ok_or(PackError::InvalidWidget)?;
        let mut raw: Value = serde_json::from_slice(bytes).map_err(|_| PackError::InvalidWidget)?;
        let declared = raw["id"].as_str().ok_or(PackError::InvalidWidget)?;
        if !declared.contains('.') {
            return Err(PackError::Builtin);
        }
        if declared != id
            || id.len() > 64
            || id.split('.').any(|part| {
                part.is_empty()
                    || part.starts_with('-')
                    || part.ends_with('-')
                    || !part
                        .bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
        {
            return Err(PackError::InvalidWidget);
        }
        if ["main", "view", "views"]
            .iter()
            .filter(|&&key| raw.get(key).is_some())
            .count()
            != 1
        {
            return Err(PackError::InvalidWidget);
        }
        // The installer supplies its own grants. Never forward metadata from the sender.
        raw.as_object_mut().ok_or(PackError::InvalidWidget)?.remove("grants");
        if let Some(settings) = raw.get_mut("settings").and_then(Value::as_array_mut) {
            for setting in settings {
                if setting["kind"] == "action"
                    && let Some(value) = setting.get_mut("default")
                {
                    policy.setting(value, &mut self.review)?;
                }
            }
        }
        let mut art_hosts = Vec::new();
        widget_values(&mut raw, policy, &mut art_hosts)?;
        art_hosts.sort();
        art_hosts.dedup();
        if !matches!(policy, Policy::Inspect) {
            self.files.insert(path, serde_json::to_vec(&raw)?);
        }
        let widget: Widget = serde_json::from_value(raw).map_err(|_| PackError::InvalidWidget)?;
        let kind = if let Some(main) = widget.main {
            archive::path(&main)?;
            if !main.ends_with(".js") || !self.files.contains_key(&format!("{prefix}{main}")) {
                return Err(PackError::InvalidWidget);
            }
            WidgetKind::Script
        } else {
            WidgetKind::Blocks
        };
        let mut keys = BTreeSet::new();
        if widget.settings.iter().any(|s| !keys.insert(&s.key)) {
            return Err(PackError::InvalidWidget);
        }
        let mut seen = BTreeSet::new();
        let wants: Vec<_> = widget.uses.into_iter().filter(|p| seen.insert(p.clone())).collect();
        let grants = match policy {
            Policy::Import { grants, .. } => wants.iter().filter(|p| grants.contains(p)).cloned().collect(),
            _ => Vec::new(),
        };
        Ok(WidgetReview {
            id: digest,
            info: WidgetInfo {
                id: WidgetId(widget.id),
                name: widget.name,
                author: widget.author,
                version: widget.version,
                kind,
                origin: WidgetOrigin::Installed,
                grants,
                min: widget.size.min,
                default: widget.size.default,
                max: widget.size.max,
                settings: widget.settings,
                emblem: widget.emblem,
                state: WidgetState::Ready,
            },
            wants,
            added_since_last: Vec::new(),
            problems: Vec::new(),
            art_hosts,
        })
    }
}

fn check_skin(skin: &Skin, files: &Folder) -> Result<(), PackError> {
    let fonts = [&skin.fonts.display, &skin.fonts.body, &skin.fonts.numeral];
    let textures = skin
        .looks
        .values()
        .filter_map(|look| look.texture.as_ref().map(|t| &t.file));
    for file in fonts
        .iter()
        .copied()
        .chain(&skin.fonts.label)
        .chain(skin.cutout.iter().flat_map(|c| &c.pieces).map(|piece| &piece.font))
        .filter_map(|font| font.file.as_ref())
        .chain(textures)
        .chain(skin.sfx.values())
    {
        archive::path(file)?;
        if !files.contains_key(&format!("skin/{file}")) {
            return Err(PackError::InvalidSkin);
        }
    }
    if let Some(folder) = &skin.icon.folder {
        archive::path(folder)?;
    }
    Ok(())
}

// Match the widget installer's sorted folder digest and per-widget limits.
fn folder_hash(files: &Folder, prefix: &str) -> Result<String, PackError> {
    let mut hash = Sha256::new();
    hash.update(b"aurestia-widget-folder\0");
    let mut total = 0;
    let mut count = 0;
    for (name, data) in files {
        let Some(path) = name.strip_prefix(prefix) else {
            continue;
        };
        count += 1;
        total += data.len();
        if count > 64 || total > 2 * 1024 * 1024 {
            return Err(PackError::InvalidWidget);
        }
        hash.update((path.len() as u64).to_le_bytes());
        hash.update(path.as_bytes());
        hash.update((data.len() as u64).to_le_bytes());
        hash.update(data);
    }
    Ok(hex(hash))
}

fn widget_values(value: &mut Value, policy: Policy<'_>, hosts: &mut Vec<String>) -> Result<(), PackError> {
    match value {
        Value::Object(fields) => {
            let picture = fields.get("kind").is_some_and(|kind| kind == "picture");
            if fields.contains_key("kind") {
                for key in ["press", "hold"] {
                    if let Some(action) = fields.get_mut(key).and_then(Value::as_object_mut) {
                        action.remove("grants");
                    }
                }
            }
            for (key, child) in fields {
                if (key == "art" || (picture && key == "default"))
                    && let Value::String(text) = child
                {
                    if text.contains(':') {
                        if !policy.link(text, hosts) {
                            *child = Value::Null;
                        }
                    } else if !text.starts_with('{') && !text.is_empty() {
                        archive::path(text)?;
                    }
                } else {
                    widget_values(child, policy, hosts)?;
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                widget_values(child, policy, hosts)?;
            }
        }
        _ => {}
    }
    Ok(())
}
