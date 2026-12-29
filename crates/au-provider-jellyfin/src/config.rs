//! What a Jellyfin source is told: address, user and how this app introduces itself.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::platform::Secret;
use au_contracts::provider::SourceConfig;
use url::Url;

use crate::invalid;

pub(crate) const CLIENT_NAME: &str = "Aurestia";
pub(crate) const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

pub(crate) struct Config {
    pub(crate) libraries: Option<Vec<String>>,
    pub(crate) base: Url,
    pub(crate) username: Option<String>,
    pub(crate) user_id: Option<String>,
    pub(crate) device_name: String,
    pub(crate) device_id: String,
}

impl Config {
    pub(crate) fn from_source(cfg: &SourceConfig) -> Result<Self, CoreError> {
        let base = parse_base(cfg.base_url.as_deref(), cfg.id)?;
        let option = |name: &str| {
            cfg.options
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let username = cfg
            .username
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let user_id = option("userId");
        let device_name = option("deviceName").unwrap_or_else(|| {
            let name = cfg.name.trim();
            if name.is_empty() {
                CLIENT_NAME.to_owned()
            } else {
                name.to_owned()
            }
        });
        let device_id = option("deviceId").unwrap_or_else(|| format!("aurestia-{}", cfg.id.0));
        Ok(Self {
            libraries: cfg.library_ids()?,
            base,
            username,
            user_id,
            device_name,
            device_id,
        })
    }

    /// The header Jellyfin reads the client, device and, when there is one, the token from.
    pub(crate) fn authorization(&self, token: Option<&Secret>) -> String {
        let device = quote_header(&self.device_name);
        let device_id = quote_header(&self.device_id);
        let mut value = format!("MediaBrowser Client=\"{CLIENT_NAME}\"");
        value.push_str(&format!(
            ", Device=\"{device}\", DeviceId=\"{device_id}\", Version=\"{CLIENT_VERSION}\""
        ));
        if let Some(token) = token {
            let token = quote_header(token.expose());
            value.push_str(&format!(", Token=\"{token}\""));
        }
        value
    }
}

fn parse_base(text: Option<&str>, id: SourceId) -> Result<Url, CoreError> {
    let text = text
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid(id, "this Jellyfin source has no address"))?;
    let mut url = Url::parse(text).map_err(|_| invalid(id, "the Jellyfin address is not a URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid(id, "a Jellyfin address must start with http:// or https://"));
    }
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    url.set_fragment(None);
    if !url.path().ends_with('/') {
        let mut path = url.path().to_owned();
        path.push('/');
        url.set_path(&path);
    }
    Ok(url)
}

fn quote_header(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '"' | '\\' => '\'',
            ch if ch.is_control() => ' ',
            ch => ch,
        })
        .collect()
}
