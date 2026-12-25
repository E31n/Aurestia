//! One walk for review, export and import so a new slot cannot silently skip consent.

use au_contracts::home::{Action, ArtRef, PackReview, Reaction, SoundRef, Tile};
use au_contracts::widget::{FieldKind, Permission};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use super::{Folder, PackError, Policy, Stage, archive, hex};

fn area(name: &str) -> Option<&'static str> {
    // The command palette decides the permission of each individual command.
    if name == "app.command" {
        return None;
    }
    match name.split_once('.')?.0 {
        "playback" | "lyrics" => Some("playback"),
        "queue" => Some("queue"),
        "track" | "playlist" | "downloads" | "sources" => Some("library"),
        "sound" => Some("sound"),
        "home" | "theme" | "app" | "web" => Some("app"),
        _ => None,
    }
}

impl Policy<'_> {
    fn action(self, action: &mut Action, review: &mut PackReview) {
        action.grants = match self {
            Self::Import { grants, .. } => Some(grants.to_vec()),
            _ => None,
        };
        if matches!(self, Self::Inspect) {
            if let Some(area) = area(&action.name) {
                let permission = Permission::Do { area: area.into() };
                if !review.wants.contains(&permission) {
                    review.wants.push(permission);
                }
            }
            review.actions.push(action.clone());
        }
    }

    pub(super) fn setting(self, value: &mut Value, review: &mut PackReview) -> Result<(), PackError> {
        if !value.is_null() {
            let mut action: Action = serde_json::from_value(value.take())?;
            self.action(&mut action, review);
            *value = serde_json::to_value(action)?;
        }
        Ok(())
    }

    pub(super) fn link(self, text: &str, hosts: &mut Vec<String>) -> bool {
        let Ok(url) = Url::parse(text) else { return false };
        let Some(host) = url.host_str() else { return false };
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        hosts.push(host.to_owned());
        match self {
            Self::Import { hosts, .. } => hosts.iter().any(|allowed| allowed.eq_ignore_ascii_case(host)),
            _ => true,
        }
    }

    fn local(self, path: &mut String, files: &mut Folder) -> Result<bool, PackError> {
        if let Self::Export { local } = self {
            // The art store separates link downloads in cache/ from originals in picked/.
            if path
                .rsplit(['/', '\\'])
                .nth(1)
                .is_some_and(|dir| dir.eq_ignore_ascii_case("cache"))
            {
                return Ok(false);
            }
            let Some(data) = local.get(path) else { return Ok(false) };
            let name = format!("media/{}", hex(Sha256::new().chain_update(data)));
            files.entry(name.clone()).or_insert_with(|| data.clone());
            *path = name;
        } else {
            archive::path(path)?;
            if !path.starts_with("media/") || !files.contains_key(path) {
                return Err(PackError::UnsafePath);
            }
            if let Self::Import { into, .. } = self {
                *path = format!("{into}/{path}");
            }
        }
        Ok(true)
    }

    fn art(self, art: &mut ArtRef, files: &mut Folder, hosts: &mut Vec<String>) -> Result<(), PackError> {
        match art {
            ArtRef::Link { url, fallback } if !self.link(url, hosts) => {
                *art = ArtRef::Builtin { id: fallback.clone() };
            }
            ArtRef::File { path } => {
                if !self.local(path, files)? {
                    *art = ArtRef::Builtin {
                        id: "dawn-relay".into(),
                    };
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn reactions(
        self,
        reactions: &mut [Reaction],
        files: &mut Folder,
        review: &mut PackReview,
    ) -> Result<(), PackError> {
        for reaction in reactions {
            if let Some(action) = &mut reaction.action {
                self.action(action, review);
            }
            if let Some(clip) = &mut reaction.clip {
                self.art(clip, files, &mut review.art_hosts)?;
            }
            let keep = match &mut reaction.sound {
                Some(SoundRef::Link { url }) => self.link(url, &mut review.art_hosts),
                Some(SoundRef::File { path }) => self.local(path, files)?,
                _ => true,
            };
            if !keep {
                reaction.sound = None;
            }
        }
        Ok(())
    }

    fn tile(self, tile: &mut Tile, files: &mut Folder, review: &mut PackReview) -> Result<(), PackError> {
        let slots = &mut tile.actions;
        for action in [
            &mut slots.tap,
            &mut slots.double,
            &mut slots.hold,
            &mut slots.scroll_up,
            &mut slots.scroll_down,
        ]
        .into_iter()
        .flatten()
        {
            self.action(action, review);
        }
        if let Some(picture) = &mut tile.style.picture {
            self.art(picture, files, &mut review.art_hosts)?;
        }
        if let Some(file) = tile.style.font.as_ref().and_then(|font| font.file.as_deref()) {
            archive::path(file)?;
        }
        let widget = review.widgets.iter().position(|w| w.info.id.0 == tile.widget);
        if widget.is_none() && tile.widget.contains('.') {
            review
                .warnings
                .push(format!("{}: missing widget {}", tile.id, tile.widget));
        }
        let Some(config) = tile.config.as_object_mut() else {
            return Ok(());
        };
        for (key, value) in config {
            let kind = widget
                .and_then(|i| review.widgets[i].info.settings.iter().find(|s| s.key == *key))
                .map(|s| &s.kind);
            // Built-ins and missing widgets have no manifest in the archive. Recognize both
            // wire forms of actions there, without reinterpreting declared text fields.
            let action_name = value.get("name").unwrap_or(value).as_str();
            let action = matches!(kind, Some(FieldKind::Action))
                || (kind.is_none()
                    && (key == "action" || action_name.is_some_and(|s| area(s).is_some() || s == "app.command")));
            let picture = matches!(kind, Some(FieldKind::Picture))
                || (kind.is_none()
                    && (value.get("kind").is_some_and(|k| k == "link" || k == "file")
                        || value
                            .as_str()
                            .is_some_and(|s| Url::parse(s).is_ok_and(|url| matches!(url.scheme(), "http" | "https")))));
            if action {
                self.setting(value, review)?;
            } else if picture && !value.is_null() {
                match value {
                    Value::String(s) => {
                        let keep = if Url::parse(s).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
                            self.link(s, &mut review.art_hosts)
                        } else if widget.is_some() && files.contains_key(&format!("widgets/{}/{s}", tile.widget)) {
                            archive::path(s)?;
                            true
                        } else {
                            self.local(s, files)?
                        };
                        if !keep {
                            *value = Value::Null;
                        }
                    }
                    _ => {
                        let mut art: ArtRef = serde_json::from_value(value.take())?;
                        self.art(&mut art, files, &mut review.art_hosts)?;
                        *value = serde_json::to_value(art)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Stage {
    pub(super) fn document(&mut self, policy: Policy<'_>) -> Result<(), PackError> {
        let doc = &mut self.doc;
        policy.art(&mut doc.scene.art, &mut self.files, &mut self.review.art_hosts)?;
        policy.reactions(&mut doc.scene.reactions, &mut self.files, &mut self.review)?;
        if let Some(hero) = &mut doc.hero {
            policy.art(&mut hero.art, &mut self.files, &mut self.review.art_hosts)?;
            policy.reactions(&mut hero.reactions, &mut self.files, &mut self.review)?;
        }
        for tile in doc
            .layouts
            .landscape
            .tiles
            .iter_mut()
            .chain(&mut doc.layouts.portrait.tiles)
        {
            policy.tile(tile, &mut self.files, &mut self.review)?;
        }
        Ok(())
    }
}
