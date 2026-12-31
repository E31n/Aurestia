//! User-initiated GitHub catalog browsing and installation. A listing is data, never an executable.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use au_contracts::engine::{CatalogPlugin, PluginCatalog, PluginInstall};
use au_contracts::error::{CoreError, ErrorCode};
use au_platform::plugins::{Book, Manifest, parse_manifest, scan};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::super::{EngineCx, Plugins, Shared};
use super::{archive, github};

const MAX_CATALOG: u64 = 256 * 1024;
const INVALID: &str = "Invalid aurestia.plugin catalog or missing release assets";

fn invalid(reason: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, reason)
}

fn repository(input: &str) -> Result<String, CoreError> {
    let input = input.trim().trim_end_matches('/');
    let path = input.strip_prefix("https://github.com/").unwrap_or(input);
    let path = path
        .strip_suffix("/releases/latest")
        .or_else(|| path.strip_suffix("/releases"))
        .unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let err = || invalid("Enter a GitHub repository URL or owner/repository");
    let (owner, name) = path.split_once('/').ok_or_else(err)?;
    if !(1..=39).contains(&owner.len())
        || owner.starts_with('-')
        || owner.ends_with('-')
        || !owner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || !simple(name, 100)
        || name == "."
        || name == ".."
    {
        return Err(err());
    }
    Ok(path.to_owned())
}

fn simple(text: &str, max: usize) -> bool {
    (1..=max).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    schema_version: u32,
    version: String,
    plugins: Vec<CatalogPlugin>,
}

fn validate_entry(entry: &CatalogPlugin) -> bool {
    let plain = |s: &str| {
        s.chars().count() <= 300
            && !s
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    };
    !entry.title.trim().is_empty()
        && plain(&entry.title)
        && plain(&entry.description)
        && plain(&entry.author)
        && simple(&entry.id, 64)
        && !entry.id.starts_with('.')
        && !entry.id.ends_with('.')
        && archive::version(&entry.version).is_some()
        && simple(&entry.asset, 180)
        && entry.asset.ends_with(".zip")
        && entry.sha256.len() == 64
        && entry
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && entry.hosts.len() <= 64
        && entry
            .hosts
            .iter()
            .all(|host| host.len() <= 253 && au_platform::plugins::is_host(host))
}

fn parse(repo: String, bytes: &[u8], release: &github::Release) -> Result<PluginCatalog, CoreError> {
    let doc: Document = serde_json::from_slice(bytes).map_err(|_| invalid(INVALID))?;
    if doc.schema_version != 1 || archive::version(&doc.version).is_none() || doc.plugins.len() > 100 {
        return Err(invalid(INVALID));
    }
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    for entry in &doc.plugins {
        let asset = release
            .named(&entry.asset, archive::MAX_ZIP)
            .ok_or_else(|| invalid(INVALID))?;
        if !validate_entry(entry)
            || !ids.insert(entry.id.to_ascii_lowercase())
            || !names.insert(entry.asset.to_ascii_lowercase())
            || asset
                .digest
                .as_ref()
                .is_some_and(|d| d != &format!("sha256:{}", entry.sha256))
        {
            return Err(invalid(INVALID));
        }
    }
    Ok(PluginCatalog {
        repository: repo,
        version: doc.version,
        digest: archive::hex(&Sha256::digest(bytes)),
        plugins: doc.plugins,
    })
}

fn online(cx: &EngineCx) -> Result<(), CoreError> {
    if cx.slices.settings.get().privacy_offline_only() {
        return Err(CoreError::new(
            ErrorCode::Offline,
            "Turn off offline-only mode to browse GitHub",
        ));
    }
    Ok(())
}

async fn load(cx: &EngineCx, input: &str) -> Result<(PluginCatalog, github::Release), CoreError> {
    let repo = repository(input)?;
    online(cx)?;
    let net = cx.net()?;
    // The release-update credential never enters this flow, including for third-party repositories.
    let release = github::Release::from_repo(net, &repo, None).await?;
    let catalog = release
        .named("aurestia.plugin", MAX_CATALOG)
        .ok_or_else(|| invalid("The latest release needs one aurestia.plugin attachment (up to 256 KiB)"))?;
    online(cx)?;
    let bytes = catalog.download_from(net, &repo, None).await?;
    if catalog
        .digest
        .as_deref()
        .is_some_and(|digest| !archive::verified(&bytes, digest))
    {
        return Err(invalid("The plugin catalog checksum does not match"));
    }
    Ok((parse(repo, &bytes, &release)?, release))
}

pub(in crate::compose::plugins) async fn browse(cx: &EngineCx, input: &str) -> Result<PluginCatalog, CoreError> {
    load(cx, input).await.map(|(catalog, _)| catalog)
}

fn verified_files(entry: &CatalogPlugin, bytes: &[u8]) -> Result<(String, String, Manifest), CoreError> {
    if !archive::verified(bytes, &format!("sha256:{}", entry.sha256)) {
        return Err(invalid("Plugin ZIP checksum does not match the catalog"));
    }
    let (json, main) = archive::script_files(&entry.id, bytes)
        .ok_or_else(|| invalid("Expected only plugin.json and main.js inside the plugin folder"))?;
    let manifest = parse_manifest(&json).map_err(|_| invalid("Invalid script manifest"))?;
    if manifest.main.as_deref() != Some("main.js")
        || !manifest.run.is_empty()
        || manifest.id != entry.id
        || manifest.version != entry.version
        || manifest.name != entry.title
        || manifest.author != entry.author
        || manifest.description != entry.description
        || manifest.hosts != entry.hosts
    {
        return Err(invalid(
            "The plugin or its permissions differ from the reviewed catalog",
        ));
    }
    Ok((json, main, manifest))
}

fn io(_: std::io::Error) -> CoreError {
    CoreError::new(ErrorCode::Internal, "Could not save the plugin files")
}

fn occupied(folder: &Path, id: &str) -> bool {
    scan(folder).iter().any(|f| f.id().eq_ignore_ascii_case(id))
}

fn install_files(shared: &Shared, repo: &str, id: &str, json: &str, main: &str) -> Result<(), CoreError> {
    let conflict = || {
        CoreError::new(
            ErrorCode::Conflict,
            "This plugin ID is already installed or reserved by another source",
        )
    };
    let root = &shared.folder;
    let destination = root.join(format!("script-{id}"));
    fs::create_dir_all(root).map_err(io)?;
    if !fs::symlink_metadata(root).map_err(io)?.is_dir()
        || occupied(root, id)
        || fs::symlink_metadata(&destination).is_ok()
    {
        return Err(conflict());
    }
    // A plugin ID also names its saved settings and secrets. Never hand a previous
    // installation's data to an unrelated publisher, even after removing its files.
    let origins = shared.data.with_file_name("plugin-repositories");
    fs::create_dir_all(&origins).map_err(io)?;
    if !fs::symlink_metadata(&origins).map_err(io)?.is_dir() {
        return Err(conflict());
    }
    let origin = origins.join(format!("script-{id}"));
    let official = repo.eq_ignore_ascii_case(github::OFFICIAL);
    let reserved = archive::PINS.iter().any(|(key, _, _)| key.eq_ignore_ascii_case(id));
    if reserved && !official {
        return Err(conflict());
    }
    if origin.try_exists().map_err(io)? {
        let prior = archive::read(&origin, 160).ok_or_else(conflict)?;
        if !prior.eq_ignore_ascii_case(repo.as_bytes()) {
            return Err(conflict());
        }
    } else if Book::load(root).0.keys().any(|key| key.eq_ignore_ascii_case(id))
        || shared.data.join(id).try_exists().map_err(io)?
    {
        return Err(conflict());
    }
    // The scanner only considers immediate children of root. A partial write is invisible.
    let staging = tempfile::tempdir_in(root).map_err(io)?;
    let folder = staging.path().join("script");
    fs::create_dir(&folder).map_err(io)?;
    fs::write(folder.join("main.js"), main).map_err(io)?;
    fs::write(folder.join("plugin.json"), json).map_err(io)?;
    if occupied(root, id) || fs::symlink_metadata(&destination).is_ok() {
        return Err(conflict());
    }
    super::save(&origin, repo.as_bytes()).map_err(io)?;
    fs::rename(folder, destination).map_err(io)?;
    Ok(())
}

impl Plugins {
    pub(in crate::compose::plugins) async fn install(
        &self,
        cx: &EngineCx,
        repository: String,
        id: String,
        digest: String,
    ) -> Result<(), CoreError> {
        let mut state = PluginInstall {
            repository,
            id,
            busy: true,
            error: None,
        };
        cx.slices.sources.update(|s| s.plugin_install = Some(state.clone()));
        let result = self.fetch_install(cx, &state.repository, &state.id, &digest).await;
        state.busy = false;
        state.error = result.as_ref().err().map(|e| e.message.to_string());
        cx.slices.sources.update(|s| s.plugin_install = Some(state.clone()));
        result
    }

    async fn fetch_install(&self, cx: &EngineCx, input: &str, id: &str, digest: &str) -> Result<(), CoreError> {
        let (catalog, release) = load(cx, input).await?;
        if catalog.digest != digest {
            return Err(CoreError::new(
                ErrorCode::Conflict,
                "The catalog changed. Refresh it and review the permissions again",
            ));
        }
        let entry = catalog
            .plugins
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| invalid(INVALID))?;
        let asset = release
            .named(&entry.asset, archive::MAX_ZIP)
            .ok_or_else(|| invalid(INVALID))?;
        online(cx)?;
        let bytes = asset.download_from(cx.net()?, &catalog.repository, None).await?;
        let (json, main, expected) = verified_files(entry, &bytes)?;
        online(cx)?;
        if self.0.now().stopped {
            return Err(invalid("The player is shutting down"));
        }
        // Older versions could store a manual plugin's credentials without a preferences entry.
        // Reject first-time adoption of such IDs before creating files or starting the script.
        let origin = self
            .0
            .data
            .with_file_name("plugin-repositories")
            .join(format!("script-{id}"));
        if !origin.try_exists().map_err(io)? {
            let store = cx.platform.secrets();
            for setting in expected
                .settings
                .iter()
                .filter(|s| s.kind == au_platform::plugins::Kind::Secret)
            {
                if store.get(&super::super::secret_key(id, &setting.key)).await?.is_some() {
                    return Err(CoreError::new(
                        ErrorCode::Conflict,
                        "This plugin ID has credentials from an earlier installation",
                    ));
                }
            }
        }
        install_files(&self.0, &catalog.repository, id, &json, &main)?;
        self.reload_except(cx, Some(id)).await;
        if self.0.now().manifest(id)? != &expected {
            return Err(invalid("The installed plugin changed during import"));
        }
        self.toggle(cx, id, true).await
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Cursor, Write};

    #[expect(clippy::unwrap_used, reason = "invalid in-memory fixtures must fail the test")]
    fn fixture() -> (CatalogPlugin, Vec<u8>, github::Release) {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            (
                "radio/plugin.json",
                r#"{"id":"radio","name":"Radio","version":"1.0.0","description":"Test","author":"Studio","main":"main.js","hosts":["example.org"]}"#,
            ),
            ("radio/main.js", "// no network activity"),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let plugin = CatalogPlugin {
            id: "radio".into(),
            title: "Radio".into(),
            version: "1.0.0".into(),
            author: "Studio".into(),
            description: "Test".into(),
            asset: "radio.zip".into(),
            sha256: archive::hex(&Sha256::digest(&bytes)),
            hosts: vec!["example.org".into()],
        };
        let release=serde_json::from_value(json!({"draft":false,"prerelease":false,"assets":[{"name":"radio.zip","state":"uploaded","id":1,"size":bytes.len(),"digest":format!("sha256:{}",plugin.sha256)}]})).unwrap();
        (plugin, bytes, release)
    }

    #[test]
    fn accepts_only_repo_links() {
        for link in [
            "https://github.com/team/radio.git",
            "team/radio",
            "https://github.com/team/radio/releases/latest/",
        ] {
            assert_eq!(repository(link).unwrap(), "team/radio");
        }
        for bad in [
            "http://github.com/team/radio",
            "https://github.com.example.org/team/radio",
            "team/..",
            "team/radio?token",
            "team/radio/other",
            "team%2fother/radio",
        ] {
            assert!(repository(bad).is_err());
        }
    }

    #[test]
    fn catalog_matches_reviewed_script() {
        let (entry, bytes, release) = fixture();
        let mut doc = json!({"schemaVersion":1,"version":"1.2.0","plugins":[entry]});
        let catalog = parse("team/radio".into(), &serde_json::to_vec(&doc).unwrap(), &release).unwrap();
        assert_eq!(catalog.plugins.as_slice(), std::slice::from_ref(&entry));
        let (manifest, main, _) = verified_files(&entry, &bytes).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let host = Plugins::new(
            temp.path().join("plugins"),
            temp.path().join("data"),
            temp.path().join("logs"),
        );
        let mut manual = Book::default();
        manual.0.entry("radio".into()).or_default();
        manual.save(&host.0.folder).unwrap();
        assert!(install_files(&host.0, "team/radio", "radio", &manifest, &main).is_err());
        Book::default().save(&host.0.folder).unwrap();
        install_files(&host.0, "team/radio", "radio", &manifest, &main).unwrap();
        assert_eq!(scan(&host.0.folder)[0].id(), "radio");
        assert!(install_files(&host.0, "team/radio", "radio", &manifest, &main).is_err());
        std::fs::remove_dir_all(host.0.folder.join("script-radio")).unwrap();
        assert!(install_files(&host.0, "other/radio", "radio", &manifest, &main).is_err());
        install_files(&host.0, "team/radio", "radio", &manifest, &main).unwrap();
        let mut changed = entry.clone();
        changed.hosts.clear();
        assert!(verified_files(&changed, &bytes).is_err());
        assert!(verified_files(&entry, &bytes[1..]).is_err());
        doc["plugins"] = json!([entry, entry]);
        assert!(parse("team/radio".into(), &serde_json::to_vec(&doc).unwrap(), &release).is_err());
        doc["plugins"] = json!([entry]);
        doc["plugins"][0]["asset"] = json!("missing.zip");
        assert!(parse("team/radio".into(), &serde_json::to_vec(&doc).unwrap(), &release).is_err());
    }
}
