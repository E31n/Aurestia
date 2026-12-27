//! Only the catalog shipped beside the executable may declare content, sizes and hashes.
//! Browsing it never contacts a server. The installer publishes complete directories atomically.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_contracts::platform::Service;
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{Net, Request};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

const LIMIT: u64 = 96 * 1024 * 1024;

#[derive(Default, Deserialize)]
struct Catalog {
    base: Option<String>,
    packs: BTreeMap<String, Entry>,
}

#[derive(Clone, Deserialize)]
struct Entry {
    bytes: u64,
    sha256: String,
}

impl Entry {
    fn valid(&self) -> bool {
        (1..=LIMIT).contains(&self.bytes)
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    }
}

pub struct Packs {
    catalog: Catalog,
    source: PathBuf,
    root: PathBuf,
    net: Arc<Net>,
    rt: Arc<dyn Runtime>,
    installing: tokio::sync::Mutex<()>,
}

pub(super) fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

impl Packs {
    pub(super) fn open(root: PathBuf, net: Arc<Net>, rt: Arc<dyn Runtime>) -> Arc<Self> {
        let exe = std::env::current_exe().ok();
        let source = exe
            .as_ref()
            .and_then(|p| p.parent())
            .map(|dir| dir.join("aurestia-packs"));
        Self::from_source(root, net, rt, source)
    }

    fn from_source(root: PathBuf, net: Arc<Net>, rt: Arc<dyn Runtime>, source: Option<PathBuf>) -> Arc<Self> {
        let mut catalog: Catalog = source
            .as_ref()
            .and_then(|dir| read_limited(&dir.join("catalog.json"), 64 * 1024).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        catalog.packs.retain(|key, entry| {
            entry.valid()
                && (key.starts_with("char_")
                    || (key == "ja" && cfg!(all(feature = "ja", not(feature = "ja-embedded")))))
        });
        Arc::new(Self {
            root,
            installing: Default::default(),
            source: source.unwrap_or_default(),
            net,
            rt,
            catalog,
        })
    }

    /// Prefer an existing distribution's pinned offline ZIP or CDN for IPADIC.
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    pub(super) fn ipadic(&self) -> Option<super::dictionaries::Pack> {
        let entry = self.catalog.packs.get("ja")?;
        let local = self.local(entry);
        let remote = self.remote(entry);
        (local.is_file() || remote.is_some()).then(|| super::dictionaries::Pack {
            local,
            remote,
            hash: entry.sha256.clone(),
            bytes: entry.bytes,
        })
    }

    fn installed(&self, entry: &Entry) -> Option<PathBuf> {
        let path = self.root.join(&entry.sha256);
        path.join(".complete").is_file().then_some(path)
    }

    fn local(&self, entry: &Entry) -> PathBuf {
        self.source.join(format!("{}.zip", entry.sha256))
    }

    fn remote(&self, entry: &Entry) -> Option<Url> {
        let base = Url::parse(self.catalog.base.as_deref()?).ok()?;
        if base.scheme() != "https"
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || !base.path().ends_with('/')
        {
            return None;
        }
        base.join(&format!("{}.zip", entry.sha256)).ok()
    }

    /// Identifier, compressed bytes, local availability and installed directory.
    pub fn items(&self) -> impl Iterator<Item = (String, u64, bool, Option<PathBuf>)> + '_ {
        self.catalog.packs.iter().filter_map(|(key, entry)| {
            let path = self.installed(entry);
            let local = self.local(entry).is_file();
            (local || path.is_some() || self.remote(entry).is_some()).then(|| (key.clone(), entry.bytes, local, path))
        })
    }

    pub fn install(self: &Arc<Self>, key: String) -> BoxFut<'static, Option<PathBuf>> {
        let packs = self.clone();
        let (send, recv) = tokio::sync::oneshot::channel();
        self.rt
            .spawn(
                "install content",
                Box::pin(async move {
                    let path = packs.fetch(&key).await;
                    let _ = send.send(path);
                }),
            )
            .detach();
        Box::pin(async move { recv.await.ok().flatten() })
    }

    async fn fetch(&self, key: &str) -> Option<PathBuf> {
        let _permit = self.installing.lock().await;
        let entry = self.catalog.packs.get(key)?.clone();
        if let Some(path) = self.installed(&entry) {
            return Some(path);
        }
        let local = self.local(&entry);
        let remote = if local.is_file() {
            None
        } else {
            let mut req = Request::get(self.remote(&entry)?, Service::Assets);
            req.public_only = true;
            req.max_bytes = Some(entry.bytes);
            req.timeout_ms = 90_000;
            Some(self.net.send(req).await.ok()?.body)
        };
        let root = self.root.clone();
        let dictionary = key == "ja";
        tokio::task::spawn_blocking(move || {
            let bytes = match remote {
                Some(bytes) => bytes,
                None => read_limited(&local, entry.bytes).ok()?,
            };
            extract(&root, &entry, &bytes, dictionary).ok()
        })
        .await
        .ok()
        .flatten()
    }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        let _ = write!(hash, "{byte:02x}");
    }
    hash
}

// Only the files the renderer consumes. This also excludes paths, device names
// and alternate streams on Windows, even in a locally generated catalog.
fn extra_layer(name: &str) -> bool {
    if matches!(name, "layers.json" | "layerParticles.json") {
        return true;
    }
    name.strip_prefix("page")
        .or_else(|| name.strip_prefix("layer"))
        .and_then(|suffix| suffix.strip_suffix(".webp"))
        .is_some_and(|index| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
}

fn extract(root: &Path, entry: &Entry, bytes: &[u8], dictionary: bool) -> io::Result<PathBuf> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidData);
    if bytes.len() as u64 != entry.bytes || digest(bytes) != entry.sha256 {
        return Err(invalid());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    if zip.len() > 256 {
        return Err(invalid());
    }
    fs::create_dir_all(root)?;
    let stage = tempfile::tempdir_in(root)?;
    let required: &[&str] = if dictionary {
        &[
            "char_def.bin",
            "dict.trie",
            "dict.vals",
            "dict.valsidx",
            "dict.words",
            "dict.wordsidx",
            "matrix.mtx",
            "metadata.json",
            "NOTICE.txt",
            "unk.bin",
        ]
    } else {
        &["model.json", "skeleton.skel", "skeleton.atlas", "page0.webp"]
    };
    let mut remaining = LIMIT;
    for i in 0..zip.len() {
        let file = zip.by_index(i)?;
        let name = file.name()?;
        if !file.is_file()
            || file.is_symlink()
            || !(required.contains(&name.as_ref()) || (!dictionary && extra_layer(&name)))
            || file.size() > remaining
        {
            return Err(invalid());
        }
        let mut out = File::create_new(stage.path().join(name.as_ref()))?;
        let expected = file.size();
        if io::copy(&mut file.take(expected + 1), &mut out)? != expected {
            return Err(invalid());
        }
        remaining -= expected;
    }
    if required.iter().any(|name| !stage.path().join(name).is_file()) {
        return Err(invalid());
    }
    File::create_new(stage.path().join(".complete"))?;
    let dest = root.join(&entry.sha256);
    fs::rename(stage.path(), &dest)?;
    Ok(dest)
}

#[cfg(test)]
mod tests;
