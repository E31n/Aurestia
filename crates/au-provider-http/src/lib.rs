//! Music from HTTP source plugins. Only the configured source receives its API token.

mod catalog;
mod client;
mod limits;
mod playlists;
mod provider;
mod scan;
mod stream;

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Secret;
use au_contracts::provider::{Capabilities, Health, SourceConfig};
use au_contracts::rt::Runtime;
use au_net::http::{Method, Net};
use serde::Deserialize;

use crate::client::Client;
use crate::limits::text;

pub struct HttpPluginProvider {
    client: Client,
    name: String,
    version: Option<String>,
    caps: Capabilities,
    stream: bool,
    video_search: bool,
}

#[derive(Deserialize)]
struct Protocol {
    asp: u64,
}

#[derive(Deserialize)]
struct Manifest {
    name: String,
    version: Option<String>,
    auth: Option<String>,
    capabilities: Vec<String>,
    indexable: Option<bool>,
}

#[derive(Deserialize)]
struct HealthReply {
    ok: bool,
    message: Option<String>,
}

impl HttpPluginProvider {
    /// Discover protocol and capabilities without credentials. A connection test then calls
    /// the provider's health method with the authentication requested by this manifest.
    pub async fn connect(
        cfg: SourceConfig,
        secret: Option<Secret>,
        net: Arc<Net>,
        rt: Arc<dyn Runtime>,
    ) -> Result<Self, CoreError> {
        let mut client = Client::new(cfg, net, rt)?;
        let response = client.send(client.request(Method::Get, &["manifest"])?).await?;
        // A later protocol need not have any of the v1 manifest fields.
        match client.decode::<Protocol>(&response)?.asp {
            1 => {}
            0 => return Err(client.error(ErrorCode::Unsupported, "the plugin protocol is too old")),
            _ => {
                return Err(client.error(
                    ErrorCode::Unsupported,
                    "update Aurestia to use this newer plugin protocol",
                ));
            }
        }
        let info: Manifest = client.decode(&response)?;
        let name = text(&info.name);
        if name.trim().is_empty() {
            return Err(client.corrupt());
        }
        match info.auth.as_deref() {
            None | Some("none") => {}
            Some("bearer") => {
                let token = secret
                    .filter(|s| !s.expose().is_empty() && s.expose().bytes().all(|b| b.is_ascii_graphic()))
                    .ok_or_else(|| client.error(ErrorCode::Unauthorized, "a plugin token is required"))?;
                client.token = Some(token);
            }
            _ => return Err(client.error(ErrorCode::Unsupported, "unsupported plugin authentication method")),
        }
        let mut caps = Capabilities::empty();
        if info.indexable == Some(true) {
            caps |= Capabilities::INDEXABLE | Capabilities::CHANGE_FEED;
        }
        let video_search = info.capabilities.iter().any(|feature| feature == "videoSearch");
        let mut stream = false;
        for feature in info.capabilities {
            caps |= match feature.as_str() {
                "search" => Capabilities::LIVE_SEARCH,
                "likes" => Capabilities::LIKES,
                "playlists" | "playlistsRead" => Capabilities::PLAYLISTS_READ,
                "playlistsWrite" => Capabilities::PLAYLISTS_WRITE,
                "lyrics" => Capabilities::LYRICS,
                "wordLyrics" => Capabilities::LYRICS | Capabilities::WORD_LYRICS,
                "similar" => Capabilities::SIMILAR,
                "report" => Capabilities::REPORT,
                "transcode" => Capabilities::TRANSCODE,
                "stream" => {
                    stream = true;
                    continue;
                }
                _ => continue,
            };
        }
        Ok(Self {
            client,
            name,
            version: info.version.as_deref().map(text),
            caps,
            stream,
            video_search,
        })
    }

    fn require(&self, capability: Capabilities) -> Result<(), CoreError> {
        if self.caps.contains(capability) {
            Ok(())
        } else {
            Err(self.unsupported())
        }
    }

    fn unsupported(&self) -> CoreError {
        self.client.error(ErrorCode::Unsupported, "this plugin cannot do that")
    }

    async fn check_health(&self) -> Result<Health, CoreError> {
        let start = self.client.rt.mono_ms();
        let reply: HealthReply = self.client.get(&["health"]).await?;
        if !reply.ok {
            return Err(self.client.error(ErrorCode::Offline, "plugin health check failed"));
        }
        Ok(Health {
            latency_ms: u32::try_from(self.client.rt.mono_ms().saturating_sub(start)).unwrap_or(u32::MAX),
            server_name: self.name.clone(),
            server_version: self.version.clone(),
            capabilities: self.caps,
            warning: reply.message.as_deref().map(text).filter(|s| !s.is_empty()),
        })
    }
}
