//! Notices changes in local folders, with a periodic rescan where watching does not work.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

use crate::paths::PreparedRoot;

const QUIET: Duration = Duration::from_secs(2);
const MAX_COLLECT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(250);
const RESCAN_MS: u64 = 30 * 60 * 1000;
const CHANNEL_CAPACITY: usize = 16;

pub(crate) struct WatchState {
    stops: Vec<Arc<AtomicBool>>,
    tasks: Vec<TaskHandle>,
}

impl WatchState {
    pub(crate) fn new() -> Self {
        Self {
            stops: Vec::new(),
            tasks: Vec::new(),
        }
    }

    pub(crate) fn stop(&self) {
        for stop in &self.stops {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

pub(crate) fn start(
    roots: &[PreparedRoot],
    rt: &Arc<dyn Runtime>,
    state: &mut WatchState,
) -> mpsc::Receiver<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
    let mut fallback: Vec<PathBuf> = Vec::new();
    let mut candidates: Vec<(PathBuf, PathBuf)> = Vec::new();
    for root in roots {
        if is_network_path(&root.watch) {
            fallback.push(root.original.clone());
        } else {
            candidates.push((root.watch.clone(), root.original.clone()));
        }
    }

    if !candidates.is_empty() {
        let (event_tx, event_rx) = std::sync::mpsc::channel::<notify::Result<Event>>();
        match RecommendedWatcher::new(
            event_tx,
            Config::default().with_event_kinds(EventKindMask::CORE),
        ) {
            Ok(mut watcher) => {
                let mut watched = false;
                let mut failed: Vec<PathBuf> = Vec::new();
                for (path, original) in &candidates {
                    match watcher.watch(path, RecursiveMode::Recursive) {
                        Ok(()) => watched = true,
                        Err(_) => {
                            tracing::warn!("cannot watch a music folder, falling back to rescans");
                            failed.push(original.clone());
                        }
                    }
                }
                if watched {
                    let stop = Arc::new(AtomicBool::new(false));
                    let stop_for_thread = Arc::clone(&stop);
                    let out = tx.clone();
                    let spawned = std::thread::Builder::new()
                        .name("au-local-watch".into())
                        .spawn(move || watch_events(watcher, event_rx, out, stop_for_thread));
                    match spawned {
                        Ok(_) => {
                            state.stops.push(stop);
                            fallback.extend(failed);
                        }
                        Err(_) => {
                            tracing::warn!("cannot start a folder watcher, falling back to rescans");
                            for (_, original) in &candidates {
                                fallback.push(original.clone());
                            }
                        }
                    }
                } else {
                    for (_, original) in &candidates {
                        fallback.push(original.clone());
                    }
                }
            }
            Err(_) => {
                tracing::warn!("cannot watch music folders, falling back to rescans");
                for (_, original) in &candidates {
                    fallback.push(original.clone());
                }
            }
        }
    }

    if !fallback.is_empty() {
        let paths = fallback;
        let out = tx.clone();
        let clock = Arc::clone(rt);
        let task: BoxFut<'static, ()> = Box::pin(async move {
            loop {
                if out.is_closed() {
                    break;
                }
                clock.sleep_ms(RESCAN_MS).await;
                if out.is_closed() {
                    break;
                }
                if out.send(paths.clone()).await.is_err() {
                    break;
                }
            }
        });
        let handle = rt.spawn("local-watch-rescan", task);
        state.tasks.push(handle);
    }

    drop(tx);
    rx
}

fn watch_events(
    _watcher: RecommendedWatcher,
    events: std::sync::mpsc::Receiver<notify::Result<Event>>,
    out: mpsc::Sender<Vec<PathBuf>>,
    stop: Arc<AtomicBool>,
) {
    let mut pending: BTreeSet<PathBuf> = BTreeSet::new();
    let mut first: Option<Instant> = None;
    let mut last: Option<Instant> = None;
    loop {
        if stop.load(Ordering::Relaxed) || out.is_closed() {
            break;
        }
        let wait = match first {
            None => POLL,
            Some(first_at) => {
                let now = Instant::now();
                let quiet_due = last.unwrap_or(first_at) + QUIET;
                let hard_due = first_at + MAX_COLLECT;
                quiet_due.min(hard_due).saturating_duration_since(now).min(POLL)
            }
        };
        match events.recv_timeout(wait) {
            Ok(Ok(event)) => {
                if event.kind.is_access() || event.paths.is_empty() {
                    continue;
                }
                let now = Instant::now();
                if first.is_none() {
                    first = Some(now);
                }
                last = Some(now);
                pending.extend(event.paths);
                if let Some(first_at) = first
                    && now.saturating_duration_since(first_at) >= MAX_COLLECT
                {
                    if !flush(&mut pending, &out) {
                        break;
                    }
                    first = None;
                    last = None;
                }
            }
            Ok(Err(_)) => {
                tracing::debug!("a folder watcher reported an error");
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(first_at) = first {
                    let now = Instant::now();
                    let quiet_due = last.unwrap_or(first_at) + QUIET;
                    let hard_due = first_at + MAX_COLLECT;
                    if now >= quiet_due || now >= hard_due {
                        if !flush(&mut pending, &out) {
                            break;
                        }
                        first = None;
                        last = None;
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = flush(&mut pending, &out);
                break;
            }
        }
    }
}

fn flush(pending: &mut BTreeSet<PathBuf>, out: &mpsc::Sender<Vec<PathBuf>>) -> bool {
    if pending.is_empty() {
        return true;
    }
    let batch: Vec<PathBuf> = std::mem::take(pending).into_iter().collect();
    out.blocking_send(batch).is_ok()
}

/// A network root reports no reliable change events, so it is rescanned instead.
fn is_network_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if text.starts_with("\\\\?\\UNC\\") {
            return true;
        }
        if text.starts_with("\\\\?\\") || text.starts_with("\\\\.\\") {
            return false;
        }
        if text.starts_with("\\\\") {
            return true;
        }
        let bytes = text.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let letter = &text[..1];
            let root = format!("{letter}:\\");
            return drive_is_remote(&root);
        }
        false
    }
    #[cfg(not(windows))]
    {
        if path.to_string_lossy().starts_with("//") {
            return true;
        }
        #[cfg(target_os = "linux")]
        {
            linux_mount_type(path).is_some_and(|kind| is_network_fs(&kind))
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn drive_is_remote(root: &str) -> bool {
    let mut wide: Vec<u16> = root.encode_utf16().collect();
    wide.push(0);
    let kind = {
        // SAFETY: `wide` is a live NUL-terminated UTF-16 buffer and `GetDriveTypeW` only reads it.
        unsafe {
            windows::Win32::Storage::FileSystem::GetDriveTypeW(windows::core::PCWSTR::from_raw(wide.as_ptr()))
        }
    };
    kind == 4
}

#[cfg(target_os = "linux")]
fn linux_mount_type(path: &Path) -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").ok()?;
    let owned = path.to_string_lossy().into_owned();
    let target = owned.as_str();
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let Some(_device) = parts.next() else {
            continue;
        };
        let Some(mount_point) = parts.next() else {
            continue;
        };
        let Some(fs_type) = parts.next() else {
            continue;
        };
        let mount_point = mount_point.replace("\\040", " ");
        let below = target == mount_point.as_str()
            || (target.starts_with(mount_point.as_str())
                && (mount_point == "/" || target.as_bytes().get(mount_point.len()) == Some(&b'/')));
        if below && best.as_ref().is_none_or(|(length, _)| mount_point.len() > *length) {
            best = Some((mount_point.len(), fs_type.to_string()));
        }
    }
    best.map(|(_, kind)| kind)
}

#[cfg(target_os = "linux")]
fn is_network_fs(kind: &str) -> bool {
    matches!(
        kind,
        "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "fuse.sshfs" | "fuse.rclone" | "davfs" | "9p" | "afp" | "afpfs"
    )
}
