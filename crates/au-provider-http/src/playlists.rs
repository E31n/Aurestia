//! Playlist summaries may omit entries. Preserve duplicate ids and their exact order.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::provider::{Capabilities, PlaylistWrite, RemotePlaylist};
use au_net::http::{Method, Request};
use serde::Deserialize;
use serde_json::json;

use crate::HttpPluginProvider;
use crate::limits::{MAX_ITEMS, text, valid_id};

#[derive(Deserialize)]
struct Listing {
    items: Vec<Playlist>,
}

#[derive(Default, Deserialize)]
struct Playlist {
    #[serde(alias = "key")]
    id: Option<String>,
    name: Option<String>,
    items: Option<Vec<Entry>>,
    revision: Option<String>,
    writable: Option<bool>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Id(String),
    Track { id: String },
}

impl HttpPluginProvider {
    pub(crate) async fn read_playlists(&self) -> Result<Vec<RemotePlaylist>, CoreError> {
        self.require(Capabilities::PLAYLISTS_READ)?;
        let listing: Listing = self.client.get(&["playlists"]).await?;
        let mut out = Vec::new();
        let mut budget = 16 * 1024 * 1024;
        let mut details = 0;
        for mut playlist in listing.items {
            if playlist.items.is_none() {
                details += 1;
                if details > 128 {
                    return Err(self.client.corrupt());
                }
                playlist = self.details(playlist, &mut budget).await?;
            }
            out.push(self.remote_playlist(playlist)?);
        }
        Ok(out)
    }

    async fn details(&self, summary: Playlist, budget: &mut usize) -> Result<Playlist, CoreError> {
        let id = summary
            .id
            .filter(|id| valid_id(id))
            .ok_or_else(|| self.client.corrupt())?;
        let request = self.client.request(Method::Get, &["playlists", &id])?;
        let response = self.client.send(request).await?;
        *budget = budget
            .checked_sub(response.body.len())
            .ok_or_else(|| self.client.corrupt())?;
        let detail: Playlist = self.client.decode(&response)?;
        if detail.id.as_ref().is_some_and(|actual| *actual != id) {
            return Err(self.client.corrupt());
        }
        Ok(Playlist {
            id: Some(id),
            name: detail.name.or(summary.name),
            revision: detail.revision.or(summary.revision),
            writable: detail.writable.or(summary.writable),
            items: detail.items,
        })
    }

    fn remote_playlist(&self, playlist: Playlist) -> Result<RemotePlaylist, CoreError> {
        let key = playlist
            .id
            .filter(|id| valid_id(id))
            .ok_or_else(|| self.client.corrupt())?;
        let name = playlist.name.ok_or_else(|| self.client.corrupt())?;
        let entries = playlist.items.ok_or_else(|| self.client.corrupt())?;
        if playlist.revision.as_deref().is_some_and(|s| !valid_revision(s)) {
            return Err(self.client.corrupt());
        }
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            let (Entry::Id(id) | Entry::Track { id }) = entry;
            if !valid_id(&id) {
                return Err(self.client.corrupt());
            }
            items.push(id);
        }
        Ok(RemotePlaylist {
            key,
            name: text(&name),
            items,
            revision: playlist.revision,
            writable: self.caps.contains(Capabilities::PLAYLISTS_WRITE) && playlist.writable.unwrap_or(true),
        })
    }

    pub(crate) async fn change_playlist(&self, op: &PlaylistWrite) -> Result<RemotePlaylist, CoreError> {
        self.require(Capabilities::PLAYLISTS_WRITE)?;
        let (req, expected) = match op {
            PlaylistWrite::Create { name, items } => {
                self.check_items(items)?;
                let mut req = self.client.request(Method::Post, &["playlists"])?;
                self.client.body(&mut req, &json!({"name": name, "items": items}))?;
                (req, None)
            }
            PlaylistWrite::Replace { key, items, base } => {
                self.check_items(items)?;
                let mut req = self.edit_request(Method::Put, key, base.as_deref())?;
                self.client.body(&mut req, &json!({"items": items}))?;
                (req, Some(key))
            }
            PlaylistWrite::Rename { key, name, base } => {
                let mut req = self.edit_request(Method::Put, key, base.as_deref())?;
                self.client.body(&mut req, &json!({"name": name}))?;
                (req, Some(key))
            }
            PlaylistWrite::Delete { key, base } => {
                let req = self.edit_request(Method::Delete, key, base.as_deref())?;
                self.client.acknowledge(req).await?;
                return Ok(RemotePlaylist {
                    key: key.clone(),
                    name: String::new(),
                    items: Vec::new(),
                    revision: None,
                    writable: false,
                });
            }
            _ => return Err(self.unsupported()),
        };
        let response = self.client.send(req).await?;
        let mut playlist: Playlist = if response.body.is_empty() {
            Playlist::default()
        } else {
            self.client.decode(&response)?
        };
        if let Some(key) = expected {
            if playlist.id.as_ref().is_some_and(|id| id != key) {
                return Err(self.client.corrupt());
            }
            playlist.id = Some(key.clone());
        }
        if playlist.items.is_none() || playlist.name.is_none() {
            let mut budget = 8 * 1024 * 1024;
            playlist = self.details(playlist, &mut budget).await?;
        }
        self.remote_playlist(playlist)
    }

    fn check_items(&self, items: &[String]) -> Result<(), CoreError> {
        if items.len() > MAX_ITEMS || items.iter().any(|id| !valid_id(id)) {
            return Err(self
                .client
                .error(ErrorCode::InvalidInput, "invalid plugin playlist items"));
        }
        Ok(())
    }

    fn edit_request(&self, method: Method, key: &str, base: Option<&str>) -> Result<Request, CoreError> {
        let mut req = self.client.request(method, &["playlists", key])?;
        if let Some(revision) = base {
            if !valid_revision(revision) {
                return Err(self.client.error(ErrorCode::InvalidInput, "invalid playlist revision"));
            }
            req.headers.insert("if-match", revision);
        }
        Ok(req)
    }
}

fn valid_revision(value: &str) -> bool {
    // A wildcard would match any revision, including an edit that the user has never seen.
    !value.is_empty()
        && value != "*"
        && value.len() <= 4096
        && value.trim() == value
        && !value.chars().any(char::is_control)
}
