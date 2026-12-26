//! Walks folders, reads what changed and hands batches to the sink.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::{RemoteTrack, ScanBatch, ScanSink, Stamp, SyncCursor};
use tokio::sync::mpsc as tokio_mpsc;

use crate::lock;
use crate::paths::PreparedRoot;
use crate::walk::{self, WalkedFolder};

const BATCH_SIZE: usize = 500;
const WORKERS: usize = 4;

struct ReadJob {
    folder: usize,
    file: usize,
    path: PathBuf,
}

struct FileRead {
    track: RemoteTrack,
    embedded_cover: bool,
}

type FileOutcome = Result<FileRead, CoreError>;

struct ReadResult {
    folder: usize,
    file: usize,
    outcome: FileOutcome,
}

struct CancelGuard(Arc<AtomicBool>);

impl Drop for CancelGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Outgoing<'a> {
    id: SourceId,
    sink: &'a mut dyn ScanSink,
    total: u32,
    done: u32,
    pending: Vec<RemoteTrack>,
}

impl Outgoing<'_> {
    fn check(&self) -> Result<(), CoreError> {
        if self.sink.cancelled() {
            Err(cancelled(self.id))
        } else {
            Ok(())
        }
    }

    async fn flush_full(&mut self) -> Result<(), CoreError> {
        while self.pending.len() >= BATCH_SIZE {
            self.check()?;
            let upserts: Vec<RemoteTrack> = self.pending.drain(..BATCH_SIZE).collect();
            self.done = self.done.saturating_add(count(upserts.len()));
            let batch = ScanBatch {
                upserts,
                removed: Vec::new(),
                done: self.done,
                total: Some(self.total),
            };
            self.sink.batch(batch).await?;
        }
        Ok(())
    }

    async fn flush_rest(&mut self) -> Result<(), CoreError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        self.check()?;
        let upserts = std::mem::take(&mut self.pending);
        self.done = self.done.saturating_add(count(upserts.len()));
        let batch = ScanBatch {
            upserts,
            removed: Vec::new(),
            done: self.done,
            total: Some(self.total),
        };
        self.sink.batch(batch).await?;
        Ok(())
    }

    async fn send_unchanged(&mut self, items: &[String]) -> Result<(), CoreError> {
        for chunk in items.chunks(BATCH_SIZE) {
            self.check()?;
            self.sink.unchanged(chunk.to_vec()).await?;
        }
        Ok(())
    }

    async fn send_removed(&mut self, removed: &[String]) -> Result<(), CoreError> {
        for chunk in removed.chunks(BATCH_SIZE) {
            self.check()?;
            self.done = self.done.saturating_add(count(chunk.len()));
            let batch = ScanBatch {
                upserts: Vec::new(),
                removed: chunk.to_vec(),
                done: self.done,
                total: Some(self.total),
            };
            self.sink.batch(batch).await?;
        }
        Ok(())
    }
}

fn count(items: usize) -> u32 {
    u32::try_from(items).unwrap_or(u32::MAX)
}

fn cancelled(id: SourceId) -> CoreError {
    CoreError::new(ErrorCode::Cancelled, "scan cancelled").from_source(id)
}

pub(crate) async fn run(
    id: SourceId,
    roots: &[PreparedRoot],
    sink: &mut dyn ScanSink,
) -> Result<SyncCursor, CoreError> {
    if sink.cancelled() {
        return Err(cancelled(id));
    }
    for root in roots {
        match std::fs::metadata(&root.native) {
            Ok(metadata) if metadata.is_dir() => {}
            _ => {
                return Err(CoreError::new(ErrorCode::Offline, "a music folder is not available").from_source(id));
            }
        }
    }
    let known = sink.known().await?;
    let folders = walk::walk_roots(id, roots)?;

    let mut known_by_folder: HashMap<String, usize> = HashMap::new();
    for item in known.keys() {
        if let Some((parent, _)) = item.rsplit_once('/') {
            *known_by_folder.entry(parent.to_string()).or_insert(0) += 1;
        }
    }

    let mut seen_items: HashSet<String> = HashSet::new();
    let mut unchanged_items: Vec<String> = Vec::new();
    let mut changed_indices: Vec<usize> = Vec::new();
    for (index, folder) in folders.iter().enumerate() {
        for file in &folder.files {
            seen_items.insert(file.item.clone());
        }
        let known_here = known_by_folder.get(&folder.folder_key).copied().unwrap_or(0);
        let mut unchanged = known_here == folder.files.len();
        if unchanged {
            for file in &folder.files {
                let same = matches!(
                    known.get(&file.item),
                    Some(stamp) if stamp.size_bytes == Some(file.size) && stamp.modified_at == file.modified_at
                );
                if !same {
                    unchanged = false;
                    break;
                }
            }
        }
        if unchanged {
            for file in &folder.files {
                unchanged_items.push(file.item.clone());
            }
        } else {
            changed_indices.push(index);
        }
    }

    let removed: Vec<String> = known
        .keys()
        .filter(|item| !seen_items.contains(item.as_str()))
        .cloned()
        .collect();
    let changed_files: usize = changed_indices.iter().map(|&index| folders[index].files.len()).sum();
    let total = count(changed_files.saturating_add(removed.len()));
    let mut out = Outgoing {
        id,
        sink,
        total,
        done: 0,
        pending: Vec::new(),
    };

    if !changed_indices.is_empty() {
        read_folders(id, &folders, &changed_indices, &known, &mut unchanged_items, &mut out).await?;
    }
    out.flush_rest().await?;
    out.send_unchanged(&unchanged_items).await?;
    out.send_removed(&removed).await?;
    Ok(SyncCursor(String::new()))
}

async fn read_folders(
    id: SourceId,
    folders: &[WalkedFolder],
    changed_indices: &[usize],
    known: &BTreeMap<String, Stamp>,
    unchanged_items: &mut Vec<String>,
    out: &mut Outgoing<'_>,
) -> Result<(), CoreError> {
    let cancel = Arc::new(AtomicBool::new(false));
    let _cancel_guard = CancelGuard(Arc::clone(&cancel));
    let (job_tx, job_rx) = mpsc::channel::<ReadJob>();
    let job_rx = Arc::new(Mutex::new(job_rx));
    let (result_tx, mut result_rx) = tokio_mpsc::channel::<ReadResult>(BATCH_SIZE);
    let mut handles: Vec<JoinHandle<()>> = Vec::with_capacity(WORKERS);

    for _ in 0..WORKERS {
        let jobs = Arc::clone(&job_rx);
        let results = result_tx.clone();
        let stop = Arc::clone(&cancel);
        let spawned = std::thread::Builder::new()
            .name("au-local-read".into())
            .spawn(move || worker_loop(&jobs, &results, &stop));
        match spawned {
            Ok(handle) => handles.push(handle),
            Err(_) => {
                return Err(CoreError::new(ErrorCode::Internal, "could not start a file reader").from_source(id));
            }
        }
    }
    drop(result_tx);

    // Allocate metadata slots only for folders the workers are reading.
    let mut results: Vec<Vec<Option<FileOutcome>>> = (0..changed_indices.len()).map(|_| Vec::new()).collect();
    let mut remaining: Vec<usize> = changed_indices
        .iter()
        .map(|&index| folders[index].files.len())
        .collect();

    let mut dispatch_failed = false;
    for (compact, &folder_index) in changed_indices.iter().enumerate() {
        let folder = &folders[folder_index];
        for (file, entry) in folder.files.iter().enumerate() {
            let job = ReadJob {
                folder: compact,
                file,
                path: entry.native.clone(),
            };
            if job_tx.send(job).is_err() {
                dispatch_failed = true;
                break;
            }
        }
        if dispatch_failed {
            break;
        }
    }
    drop(job_tx);
    if dispatch_failed {
        return Err(CoreError::new(ErrorCode::Internal, "a file reader stopped early").from_source(id));
    }

    while let Some(result) = result_rx.recv().await {
        out.check()?;
        let ReadResult {
            folder: compact,
            file,
            outcome,
        } = result;
        if results[compact].is_empty() {
            results[compact].resize_with(remaining[compact], || None);
        }
        results[compact][file] = Some(outcome);
        remaining[compact] = remaining[compact].saturating_sub(1);
        if remaining[compact] != 0 {
            continue;
        }
        let folder = &folders[changed_indices[compact]];
        let slots = std::mem::take(&mut results[compact]);
        let mut tracks: Vec<RemoteTrack> = Vec::new();
        let mut failed: u32 = 0;
        for (file_index, slot) in slots.into_iter().enumerate() {
            let Some(outcome) = slot else {
                failed = failed.saturating_add(1);
                continue;
            };
            match outcome {
                Ok(read) => {
                    let mut track = read.track;
                    let entry = &folder.files[file_index];
                    track.item = entry.item.clone();
                    track.cover_key = if read.embedded_cover || folder.folder_has_cover {
                        Some(entry.item.clone())
                    } else {
                        None
                    };
                    tracks.push(track);
                }
                Err(error) => {
                    // A full scan infers removals from unseen items. Keep the
                    // previous tags and stamp so a later scan retries the read.
                    let item = &folder.files[file_index].item;
                    if known.contains_key(item) {
                        unchanged_items.push(item.clone());
                    }
                    tracing::debug!(code = ?error.code, "skipping an unreadable audio file");
                    failed = failed.saturating_add(1);
                }
            }
        }
        au_meta::read::mark_compilations(&mut tracks);
        out.done = out.done.saturating_add(failed);
        out.pending.extend(tracks);
        out.flush_full().await?;
    }

    for handle in handles {
        let _ = handle.join();
    }
    if remaining.iter().any(|&left| left != 0) {
        return Err(CoreError::new(ErrorCode::Internal, "not every audio file was read").from_source(id));
    }
    Ok(())
}

fn worker_loop(
    jobs: &Arc<Mutex<Receiver<ReadJob>>>,
    results: &tokio_mpsc::Sender<ReadResult>,
    cancel: &Arc<AtomicBool>,
) {
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let job = {
            let receiver = lock(jobs.as_ref());
            match receiver.recv() {
                Ok(job) => job,
                Err(_) => break,
            }
        };
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let outcome = read_job(&job);
        let result = ReadResult {
            folder: job.folder,
            file: job.file,
            outcome,
        };
        if results.blocking_send(result).is_err() {
            break;
        }
    }
}

fn read_job(job: &ReadJob) -> Result<FileRead, CoreError> {
    let meta = au_meta::read::read_file(&job.path)?;
    Ok(FileRead {
        track: meta.track,
        embedded_cover: meta.embedded_cover,
    })
}
