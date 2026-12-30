//! A verified copy in private app data shadows an exact official install. Removing or
//! editing that install stops the copy from being selected. The original stays intact.

mod archive;
mod catalog;
mod github;

pub(super) use self::catalog::browse;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use au_contracts::engine::SettingsSlice;
use au_contracts::platform::SecretStore;
use au_contracts::rt::TaskHandle;
use au_net::http::Net;
use au_platform::plugins::{Found, Manifest};

use self::archive::{MAX_ZIP, Script, official, read, unpack};
use self::github::Release;
use super::{EngineCx, Job, Now, Shared};

const DAY: i64 = 86_400_000;
pub(super) const ACCESS: &str = "aurestia:plugin-release-access";
const DIGEST: usize = 71; // "sha256:" and 64 hex digits
const PRIVATE_CHECK: &str = "checked-private";

pub(super) fn forget_private_check(data: &Path) {
    let root = data.with_file_name("plugin-updates");
    if fs::symlink_metadata(&root).is_ok_and(|m| m.is_dir()) {
        let _ = fs::remove_file(root.join(PRIVATE_CHECK));
    }
}

/// Only remove updater-owned records for this plugin. The displayed version
/// can be newer than the original import that determined the cache key.
#[cfg(target_os = "android")]
pub(super) fn uninstall(data: &Path, id: &str) -> std::io::Result<()> {
    use std::io::ErrorKind;

    let root = data.with_file_name("plugin-updates");
    match fs::symlink_metadata(&root) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(ErrorKind::InvalidInput.into()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    for &(name, _, hash) in archive::PINS {
        if name != id {
            continue;
        }
        for extension in ["next", "seen", "active"] {
            if let Err(error) = fs::remove_file(root.join(format!("{hash}.{extension}")))
                && error.kind() != ErrorKind::NotFound
            {
                return Err(error);
            }
        }
    }
    Ok(())
}

// Dropping a task requests cancellation. A response may already be ready,
// so serialize writes with reload, credential changes and uninstallation.
struct Session {
    shared: Weak<Shared>,
    generation: u64,
}

impl Session {
    fn current<T>(&self, work: impl FnOnce(&Now) -> T) -> Option<T> {
        let shared = self.shared.upgrade()?;
        let now = shared.now();
        (now.updater.is_some() && now.update_generation == self.generation).then(|| work(&now))
    }
}

#[derive(Clone, Default)]
pub(super) struct Copies {
    pub active: Option<Arc<Script>>,
    pub pending: Option<Arc<Pending>>,
}

pub(super) struct Pending {
    pub script: Arc<Script>,
    record: Vec<u8>,
    target: PathBuf,
}

pub(super) struct Target {
    id: String,
    next: PathBuf,
}

fn inspected(next: &Path, digest: &str) -> bool {
    read(&next.with_extension("seen"), DIGEST as u64).as_deref() == Some(digest.as_bytes())
}

impl Pending {
    fn retire(&self, failed: bool) {
        let next = self.target.with_extension("next");
        // A newer download may have finished while this script was loading.
        if read(&next, MAX_ZIP + DIGEST as u64).as_deref() != Some(self.record.as_slice()) {
            return;
        }
        if failed {
            let _ = save(&next.with_extension("seen"), self.script.digest.as_bytes());
        }
        let _ = fs::remove_file(next);
    }
}

pub(super) fn enabled(settings: &SettingsSlice) -> bool {
    settings.plugins_auto_update() && !settings.privacy_offline_only()
}

// The digest and the ZIP form one atomic record. Never trust an unpacked directory,
// accept a receipt from the import tree, or use an ID as a filesystem path here.
fn cached(path: &Path, old: &Manifest) -> Option<(Arc<Script>, Vec<u8>)> {
    let record = read(path, MAX_ZIP + DIGEST as u64)?;
    let (hash, bytes) = record.split_at_checked(DIGEST)?;
    let script = unpack(old, bytes, std::str::from_utf8(hash).ok()?)?;
    Some((Arc::new(script), record))
}

fn stage(path: &Path, bytes: &[u8]) -> std::io::Result<tempfile::NamedTempFile> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    stage(path, bytes)?.persist(path)?;
    Ok(())
}

/// Snapshot staged updates before starting the background check. Never switch
/// a running script or run a disabled plugin to check whether it loads.
pub(super) fn prepare(data: &Path, found: &mut [Found]) -> (BTreeMap<String, Copies>, Vec<Target>) {
    // A sibling of plugin storage, outside both the import tree and every
    // sandbox's writable data directory, even when config and data coincide.
    let root = data.with_file_name("plugin-updates");
    let mut copies = BTreeMap::new();
    if fs::symlink_metadata(&root).is_ok_and(|m| !m.is_dir()) {
        return (copies, Vec::new());
    }
    let mut targets = Vec::new();
    for plugin in found {
        let Some(pin) = official(plugin) else { continue };
        let Ok(current) = &mut plugin.manifest else { continue };
        let target = root.join(format!("{pin}.active"));
        let next = root.join(format!("{pin}.next"));
        let active = cached(&target, current).map(|(script, _)| script);
        if let Some(script) = &active {
            *current = script.manifest.clone();
        }
        let pending = cached(&next, current)
            .filter(|(script, _)| !inspected(&next, &script.digest))
            .map(|(script, record)| Arc::new(Pending { script, record, target }));
        targets.push(Target {
            id: current.id.clone(),
            next,
        });
        copies.insert(current.id.clone(), Copies { active, pending });
    }
    (copies, targets)
}

pub(super) fn watch(cx: &EngineCx, shared: &Arc<Shared>, generation: u64, targets: Vec<Target>) -> Option<TaskHandle> {
    if targets.is_empty() {
        return None;
    }
    let net = cx.net().ok()?.clone();
    let root = shared.data.with_file_name("plugin-updates");
    let session = Session {
        shared: Arc::downgrade(shared),
        generation,
    };
    let store = cx.platform.secrets();
    let rt = cx.rt.clone();
    let mut settings = cx.slices.settings.watch();
    Some(cx.rt.spawn(
        "plugin updates",
        Box::pin(async move {
            // Also respond to opting in after launch. Dropping the check on opt-out
            // cancels the current request and prevents further asset requests.
            loop {
                if settings.wait_for(|s| enabled(s)).await.is_err() {
                    return;
                }
                tokio::select! {
                    biased;
                    result = settings.wait_for(|s| !enabled(s)) => {
                        if result.is_err() {
                            return;
                        }
                    }
                    () = async {
                        check(&net, &root, &targets, rt.unix_ms(), store.as_ref(), &session).await;
                        rt.sleep_ms(DAY as u64).await;
                    } => {}
                }
            }
        }),
    ))
}

async fn check(net: &Net, root: &Path, targets: &[Target], now: i64, store: &dyn SecretStore, session: &Session) {
    let Ok(access) = store.get(ACCESS).await else { return };
    let stamp = root.join(if access.is_some() { PRIVATE_CHECK } else { "checked" });
    if let Some(last) = read(&stamp, 8).and_then(|s| s.try_into().ok()).map(i64::from_le_bytes)
        && (0..DAY).contains(&now.saturating_sub(last))
    {
        return;
    }
    // Count attempts as well as successes. Restarting offline should not hammer GitHub.
    if !matches!(
        session.current(|_| fs::create_dir_all(root).and_then(|()| save(&stamp, &now.to_le_bytes()))),
        Some(Ok(()))
    ) {
        return;
    }
    let Some(release) = Release::latest(net, access.as_ref()).await else {
        tracing::debug!("no accessible stable plugin release");
        return;
    };
    for target in targets {
        let Some(asset) = release.asset(&target.id) else {
            continue;
        };
        let Some(digest) = &asset.digest else { continue };
        // Only a successfully loaded script is the baseline. A replacement ZIP
        // may fix a broken candidate without changing its version number.
        let Some(current) = session
            .current(|state| {
                let copies = state.copies.get(&target.id)?;
                if copies.active.as_ref().is_some_and(|script| script.digest == *digest) {
                    return None;
                }
                state.manifest(&target.id).ok().cloned()
            })
            .flatten()
        else {
            continue;
        };
        if inspected(&target.next, digest) {
            continue;
        }
        let staged = cached(&target.next, &current).map(|(script, _)| script);
        if staged.as_ref().is_some_and(|script| script.digest == *digest) {
            continue;
        }
        let Some(bytes) = asset.download(net, access.as_ref()).await else {
            continue;
        };
        let Some(update) = unpack(&current, &bytes, digest) else {
            // Remember only a complete, verified download. A truncated or corrupt
            // response should be retried even when the upstream digest is unchanged.
            if archive::verified(&bytes, digest) {
                let _ = session.current(|_| save(&target.next.with_extension("seen"), digest.as_bytes()));
            }
            continue;
        };
        if staged
            .as_ref()
            .is_some_and(|old| archive::version(&old.manifest.version) > archive::version(&update.manifest.version))
        {
            continue;
        }
        let mut record = digest.as_bytes().to_vec();
        record.extend_from_slice(&bytes);
        if let Some(Err(_)) = session.current(|state| {
            if state.manifest(&target.id).ok() != Some(&current) {
                return Ok(());
            }
            save(&target.next, &record)
        }) {
            tracing::warn!("could not stage a plugin update");
        }
    }
}

impl Job {
    pub(super) fn reject(&self, pending: &Pending) {
        let id = &self.manifest.id;
        let mut now = self.shared.now();
        if now.runs.get(id).is_some_and(|run| run.number == self.number)
            && let Some(copies) = now.copies.get_mut(id)
            && copies.pending.as_deref().is_some_and(|p| std::ptr::eq(p, pending))
        {
            pending.retire(true);
            copies.pending = None;
        }
    }

    /// Commit only the exact bytes that passed the sandbox's real load step.
    pub(super) fn activate(&self, pending: &Pending) -> bool {
        let id = &self.manifest.id;
        // Flush before taking the host lock. Only the rename and in-memory
        // switch must be indivisible with respect to a reload or another run.
        let Ok(staged) = stage(&pending.target, &pending.record) else {
            return false;
        };
        let mut now = self.shared.now();
        if !enabled(&self.cx.slices.settings.get())
            || now.runs.get(id).is_none_or(|run| run.number != self.number)
            || now
                .copies
                .get(id)
                .and_then(|c| c.pending.as_deref())
                .is_none_or(|p| !std::ptr::eq(p, pending))
        {
            return false;
        }
        let Some(plugin) = now.found.iter_mut().find(|p| p.id() == *id) else {
            return false;
        };
        if staged.persist(&pending.target).is_err() {
            tracing::warn!("could not activate a plugin update");
            return false;
        }
        plugin.manifest = Ok(pending.script.manifest.clone());
        pending.retire(false);
        now.copies.insert(
            id.clone(),
            Copies {
                active: Some(pending.script.clone()),
                pending: None,
            },
        );
        drop(now);
        self.shared.publish(&self.cx);
        true
    }
}
