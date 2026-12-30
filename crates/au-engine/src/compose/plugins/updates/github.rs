//! Only GitHub release assets. The optional credential is scoped to the official repository.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Secret, Service};
use au_net::http::{Net, Request, Retry};
use serde::Deserialize;
use url::Url;

use super::{DIGEST, archive::MAX_ZIP};

pub(super) const OFFICIAL: &str = "E31n/Aurestia-Plugins";

fn api(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases")
}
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

fn request(repo: &str, path: &str, accept: &str, max: u64, access: Option<&Secret>) -> Option<Request> {
    let url = Url::parse(&format!("{}/{path}", api(repo))).ok()?;
    let mut req = Request::get(url, Service::Assets);
    req.headers
        .insert("user-agent", concat!("Aurestia/", env!("CARGO_PKG_VERSION")));
    req.headers.insert("accept", accept);
    // The network layer strips authorization before any cross-origin redirect.
    if let Some(access) = access.filter(|_| repo.eq_ignore_ascii_case(OFFICIAL)) {
        req.headers
            .insert("authorization", format!("Bearer {}", access.expose()));
    }
    req.public_only = true;
    req.max_bytes = Some(max);
    req.timeout_ms = 20_000;
    req.retry = Retry::NONE;
    Some(req)
}

fn bad_release() -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, "Invalid GitHub release data")
}

fn check_response(response: &au_net::http::Response) -> Result<(), CoreError> {
    match response.status {
        200 => Ok(()),
        404 => Err(CoreError::new(ErrorCode::NotFound, "GitHub release or asset not found")),
        429 | 403
            if response.status == 429
                || response.headers.get("x-ratelimit-remaining") == Some("0")
                || response.headers.get("retry-after").is_some() =>
        {
            Err(CoreError::new(
                ErrorCode::RateLimited {
                    retry_after_ms: response.headers.retry_after_ms(),
                },
                "GitHub request limit reached. Try again later",
            ))
        }
        401 | 403 => Err(CoreError::new(
            ErrorCode::PermissionDenied,
            "GitHub denied access to this release",
        )),
        _ => Err(CoreError::new(
            ErrorCode::Internal,
            "GitHub could not serve this release. Try again later",
        )),
    }
}

impl Release {
    pub async fn latest(net: &Net, access: Option<&Secret>) -> Option<Self> {
        Self::from_repo(net, OFFICIAL, access).await.ok()
    }

    pub(super) async fn from_repo(net: &Net, repo: &str, access: Option<&Secret>) -> Result<Self, CoreError> {
        let req = request(repo, "latest", "application/vnd.github+json", META, access).ok_or_else(bad_release)?;
        let response = net
            .send_checked_success(req, |url| url.as_str() == format!("{}/latest", api(repo)))
            .await?;
        check_response(&response)?;
        let release: Self = response.json().map_err(|_| bad_release())?;
        (!release.draft && !release.prerelease)
            .then_some(release)
            .ok_or_else(bad_release)
    }

    pub(super) fn named(&self, name: &str, limit: u64) -> Option<&Asset> {
        let mut matching = self.assets.iter().filter(|asset| asset.name == name);
        let asset = matching.next()?;
        (matching.next().is_none() && asset.state == "uploaded" && (1..=limit).contains(&asset.size)).then_some(asset)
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
        self.download_from(net, OFFICIAL, access).await.ok()
    }

    pub(super) async fn download_from(
        &self,
        net: &Net,
        repo: &str,
        access: Option<&Secret>,
    ) -> Result<Vec<u8>, CoreError> {
        // GitHub can serve the bytes itself or redirect to a signed storage URL.
        let path = format!("assets/{}", self.id);
        let endpoint = format!("{}/{path}", api(repo));
        let req = request(repo, &path, "application/octet-stream", self.size, access).ok_or_else(bad_release)?;
        let response = net
            .send_checked_success(req, |url| {
                url.scheme() == "https"
                    && url.port().is_none()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && (url.as_str() == endpoint
                        || matches!(
                            url.host_str(),
                            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
                        ))
            })
            .await?;
        check_response(&response)?;
        (response.body.len() as u64 == self.size)
            .then_some(response.body)
            .ok_or_else(bad_release)
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use au_contracts::rt::BoxFut;
    use au_net::http::{BodyStream, Headers, NetConfig, Transport, TransportRequest};
    use std::sync::Arc;

    struct Reply(u16, bool);

    impl Transport for Reply {
        fn execute(&self, req: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
            Box::pin(async move {
                let mut headers = Headers::new();
                if self.1 {
                    headers.insert("x-ratelimit-remaining", "0");
                    headers.insert("retry-after", "15");
                }
                headers.insert("content-length", "512");
                Ok(BodyStream::from_stream(
                    self.0,
                    req.url,
                    headers,
                    futures_util::stream::iter([Ok(vec![0; 512])]),
                ))
            })
        }
    }

    #[tokio::test]
    async fn github_failures_keep_their_recovery_advice() {
        for (status, limited, code) in [
            (
                403,
                true,
                ErrorCode::RateLimited {
                    retry_after_ms: Some(15_000),
                },
            ),
            (403, false, ErrorCode::PermissionDenied),
            (404, false, ErrorCode::NotFound),
            (502, false, ErrorCode::Internal),
            (503, false, ErrorCode::Internal),
        ] {
            let config = NetConfig {
                transport: Some(Arc::new(Reply(status, limited))),
                ..NetConfig::default()
            };
            let net = Net::new(config, au_testkit::FakeRuntime::new());
            let result = Release::from_repo(&net, "team/music", None).await;
            assert_eq!(result.err().unwrap().code, code);
            let asset = Asset {
                id: 1,
                name: "aurestia.plugin".into(),
                state: "uploaded".into(),
                size: 300,
                digest: None,
            };
            let result = asset.download_from(&net, "team/music", None).await;
            assert_eq!(result.unwrap_err().code, code);
        }
    }
}
