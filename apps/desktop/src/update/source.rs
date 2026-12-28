use super::{Report, Status, install};
use ring::{digest, signature};
use semver::Version;
use serde::Deserialize;
use std::{collections::BTreeMap, process::Stdio, sync::Arc, time::Duration};
use tokio::io::AsyncReadExt;

const KEY: &[u8; 44] = include_bytes!("public.der");
const REPO: &str = "E31n/Aurestia";
const FEED: &str = "aurestia-update.json";
const META: u64 = 128 * 1024;
const MAX: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
struct Envelope {
    signed: String,
    signature: Vec<u8>,
}
#[derive(Deserialize)]
struct Manifest {
    version: String,
    files: BTreeMap<String, Asset>,
}
#[derive(Deserialize)]
struct Asset {
    size: u64,
    sha256: String,
}

fn parse(bytes: &[u8], key: &[u8], version: &str, name: &str) -> Result<Asset, Status> {
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| Status::Invalid)?;
    signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(envelope.signed.as_bytes(), &envelope.signature)
        .map_err(|_| Status::Invalid)?;
    let mut manifest: Manifest = serde_json::from_str(&envelope.signed).map_err(|_| Status::Invalid)?;
    if manifest.version != version {
        return Err(Status::Invalid);
    }
    let asset = manifest.files.remove(name).ok_or(Status::Invalid)?;
    if !(1..=MAX).contains(&asset.size) {
        return Err(Status::Invalid);
    }
    Ok(asset)
}

fn newer(tag: &str, current: &str) -> Result<String, Status> {
    let version = tag
        .strip_prefix('v')
        .and_then(|v| Version::parse(v).ok())
        .ok_or(Status::Invalid)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(Status::Invalid);
    }
    if version <= Version::parse(current).map_err(|_| Status::Invalid)? {
        return Err(Status::Current);
    }
    Ok(version.to_string())
}

fn verify(asset: &Asset, bytes: &[u8]) -> Result<(), Status> {
    let hash = digest::digest(&digest::SHA256, bytes);
    let actual: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if bytes.len() as u64 != asset.size || actual != asset.sha256 {
        return Err(Status::Invalid);
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Request<'a> {
    Latest,
    Published,
    Asset(&'a str, &'a str),
}

// GitHub has no "latest" release until a stable version is published.
// Only a successful listing can distinguish this from missing repository access.
fn missing_latest(bytes: &[u8]) -> Status {
    #[derive(Deserialize)]
    struct Release {
        #[serde(alias = "isPrerelease")]
        prerelease: bool,
    }
    match serde_json::from_slice::<Vec<Release>>(bytes) {
        Ok(releases) if releases.iter().all(|release| release.prerelease) => Status::NoStableRelease,
        _ => Status::Unavailable,
    }
}

enum Source {
    Public(reqwest::Client),
    Private,
}
impl Source {
    async fn load(&self, request: Request<'_>, max: u64) -> Result<Vec<u8>, Status> {
        let mut data = Vec::new();
        match self {
            Self::Public(client) => {
                let url = match request {
                    Request::Asset(tag, name) => format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
                    Request::Latest => format!("https://api.github.com/repos/{REPO}/releases/latest"),
                    Request::Published => format!("https://api.github.com/repos/{REPO}/releases?per_page=1"),
                };
                let response = client.get(url).send().await.map_err(|_| Status::Unavailable)?;
                if matches!(request, Request::Latest) && response.status() == reqwest::StatusCode::NOT_FOUND {
                    return Err(Status::NoStableRelease);
                }
                let mut response = response.error_for_status().map_err(|_| Status::Unavailable)?;
                if response.content_length().is_some_and(|size| size > max) {
                    return Err(Status::Invalid);
                }
                while let Some(chunk) = response.chunk().await.map_err(|_| Status::Unavailable)? {
                    if data.len() + chunk.len() > max as usize {
                        return Err(Status::Invalid);
                    }
                    data.extend_from_slice(&chunk);
                }
            }
            Self::Private => {
                // Only use an installed CLI on an absolute PATH entry, never a gh.exe next to a song.
                let exe = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join(if cfg!(windows) { "gh.exe" } else { "gh" }))
                    .find(|p| p.is_file())
                    .ok_or(Status::Unavailable)?;
                let mut cmd = tokio::process::Command::new(exe);
                #[cfg(windows)]
                cmd.creation_flags(0x08000000);
                cmd.env("GH_PROMPT_DISABLED", "1")
                    .env("GH_NO_UPDATE_NOTIFIER", "1")
                    .kill_on_drop(true)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());
                match request {
                    Request::Asset(tag, name) => {
                        cmd.args(["release", "download", tag, "--pattern", name, "--output", "-"])
                    }
                    Request::Latest => cmd.args(["release", "view", "--json", "tagName"]),
                    Request::Published => cmd.args([
                        "release",
                        "list",
                        "--exclude-drafts",
                        "--exclude-pre-releases",
                        "--limit",
                        "1",
                        "--json",
                        "isPrerelease",
                    ]),
                };
                let mut child = cmd
                    .arg("--repo")
                    .arg(format!("github.com/{REPO}"))
                    .spawn()
                    .map_err(|_| Status::Unavailable)?;
                child
                    .stdout
                    .take()
                    .ok_or(Status::Unavailable)?
                    .take(max + 1)
                    .read_to_end(&mut data)
                    .await
                    .map_err(|_| Status::Unavailable)?;
                if data.len() > max as usize {
                    return Err(Status::Invalid);
                }
                if !child.wait().await.is_ok_and(|result| result.success()) {
                    return Err(Status::Unavailable);
                }
            }
        }
        Ok(data)
    }
}

pub(super) async fn fetch(platform: &str, private: bool, report: &Report) -> Result<install::Staged, Status> {
    let source = if private {
        Source::Private
    } else {
        Source::Public(
            reqwest::Client::builder()
                .https_only(true)
                .user_agent(concat!("Aurestia/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .build()
                .map_err(|_| Status::Unavailable)?,
        )
    };
    #[derive(Deserialize)]
    struct Release {
        #[serde(alias = "tagName")]
        tag_name: String,
    }
    let metadata = match source.load(Request::Latest, META).await {
        // A public 404 can also mean a private repo. gh exposes both cases
        // as a failed command, without a machine-readable exit code.
        Err(status) if status == Status::NoStableRelease || (private && status == Status::Unavailable) => {
            return Err(missing_latest(&source.load(Request::Published, META).await?));
        }
        result => result?,
    };
    let latest: Release = serde_json::from_slice(&metadata).map_err(|_| Status::Unavailable)?;
    let tag = &latest.tag_name;
    let version = newer(tag, env!("CARGO_PKG_VERSION"))?;
    let name = format!("aurestia-{version}-{platform}");
    let manifest = source.load(Request::Asset(tag, FEED), META).await?;
    let asset = parse(&manifest, &KEY[12..], &version, &name)?;
    report.send_replace(Arc::new(Status::Downloading(version.clone())));
    let bytes = source.load(Request::Asset(tag, &name), asset.size).await?;
    tokio::task::spawn_blocking(move || {
        verify(&asset, &bytes)?;
        install::stage(bytes, version).map_err(|_| Status::Managed)
    })
    .await
    .map_err(|_| Status::Invalid)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair as _};
    #[test]
    fn missing_latest_requires_a_readable_release_list() {
        assert_eq!(missing_latest(b"[]"), Status::NoStableRelease);
        assert_eq!(missing_latest(br#"[{"prerelease":true}]"#), Status::NoStableRelease);
        for response in [r#"[{"isPrerelease":false}]"#, r#"{"message":"Not Found"}"#, "[{}]", ""] {
            assert_eq!(missing_latest(response.as_bytes()), Status::Unavailable);
        }
    }

    #[test]
    fn accepts_only_newer_stable_tags() {
        assert_eq!(newer("v0.10.0", "0.9.0").as_deref(), Ok("0.10.0"));
        for tag in [
            "v0.1.0",
            "v0.0.9",
            "v0.2.0-rc.1",
            "v0.2.0+local",
            "latest",
            "v1.2.3/path",
        ] {
            assert!(newer(tag, "0.1.0").is_err());
        }
    }
    #[test]
    fn signatures_bind_target_version_size_and_contents() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap_or_else(|_| unreachable!());
        let signed = r#"{"version":"0.2.0","files":{"win":{"size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}}}"#;
        let data = serde_json::json!({"signed":signed,"signature":pair.sign(signed.as_bytes()).as_ref()}).to_string();
        let key = pair.public_key().as_ref();
        let asset = parse(data.as_bytes(), key, "0.2.0", "win").unwrap_or_else(|_| unreachable!());
        assert!(verify(&asset, b"abc").is_ok());
        assert!(verify(&asset, b"abd").is_err());
        assert!(parse(data.as_bytes(), key, "0.3.0", "win").is_err());
        assert!(parse(data.as_bytes(), key, "0.2.0", "linux").is_err());
        assert!(parse(data.as_bytes(), &KEY[12..], "0.2.0", "win").is_err());
        assert!(parse(data.replace("win", "mac").as_bytes(), key, "0.2.0", "mac").is_err());
    }
}
