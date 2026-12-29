//! The repository, asset endpoint and allowed redirect targets are all fixed here.

use au_contracts::platform::{Secret, Service};
use au_net::http::{Net, Request, Retry};
use serde::Deserialize;
use url::Url;

use super::{DIGEST, archive::MAX_ZIP};

const API: &str = "https://api.github.com/repos/E31n/Aurestia-Plugins/releases";
const META: u64 = 256 * 1024;

#[derive(Deserialize)]
pub(super) struct Release {
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(super) struct Asset {
    id: u64,
    name: String,
    state: String,
    size: u64,
    pub digest: Option<String>,
}

fn request(path: &str, accept: &str, max: u64, access: Option<&Secret>) -> Option<Request> {
    let url = Url::parse(&format!("{API}/{path}")).ok()?;
    let mut req = Request::get(url, Service::Assets);
    req.headers
        .insert("user-agent", concat!("Aurestia/", env!("CARGO_PKG_VERSION")));
    req.headers.insert("accept", accept);
    // The network layer strips authorization before any cross-origin redirect.
    if let Some(access) = access {
        req.headers
            .insert("authorization", format!("Bearer {}", access.expose()));
    }
    req.public_only = true;
    req.max_bytes = Some(max);
    req.timeout_ms = 20_000;
    req.retry = Retry::NONE;
    Some(req)
}

impl Release {
    pub async fn latest(net: &Net, access: Option<&Secret>) -> Option<Self> {
        let req = request("latest", "application/vnd.github+json", META, access)?;
        let response = net
            .send_checked(req, |url| url.as_str() == format!("{API}/latest"))
            .await
            .ok()?;
        if response.status != 200 {
            return None;
        }
        let release: Self = response.json().ok()?;
        (!release.draft && !release.prerelease).then_some(release)
    }

    pub fn asset(&self, id: &str) -> Option<&Asset> {
        // Permit a project prefix or a version suffix, but never take the all-in-one ZIP.
        let mut matches = self.assets.iter().filter(|a| {
            a.name.strip_suffix(".zip").is_some_and(|stem| {
                stem.split_once(id).is_some_and(|(left, right)| {
                    (left.is_empty() || left.ends_with(['-', '_', '.']))
                        && (right.is_empty() || right.starts_with(['-', '_', '.']))
                })
            })
        });
        let asset = matches.next()?;
        (matches.next().is_none()
            && asset.state == "uploaded"
            && (1..=MAX_ZIP).contains(&asset.size)
            && asset.digest.as_ref()?.len() == DIGEST
            && asset
                .digest
                .as_ref()?
                .strip_prefix("sha256:")?
                .bytes()
                .all(|b| b.is_ascii_hexdigit()))
        .then_some(asset)
    }
}

impl Asset {
    pub async fn download(&self, net: &Net, access: Option<&Secret>) -> Option<Vec<u8>> {
        // GitHub can serve the bytes itself or redirect to a signed storage URL.
        let req = request(
            &format!("assets/{}", self.id),
            "application/octet-stream",
            self.size,
            access,
        )?;
        let response = net
            .send_checked(req, |url| {
                url.scheme() == "https"
                    && url.port().is_none()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && (url.as_str().starts_with(&format!("{API}/assets/"))
                        || matches!(
                            url.host_str(),
                            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
                        ))
            })
            .await
            .ok()?;
        (response.status == 200 && response.body.len() as u64 == self.size).then_some(response.body)
    }
}
