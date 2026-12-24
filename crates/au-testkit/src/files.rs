//! A disk in memory.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Dirs, FileInfo, Files};
use au_contracts::rt::BoxFut;

use crate::{START, lock, now};

/// The app's own folders, as [`FakePlatform`](crate::FakePlatform) names them: `/data`, `/cache` and `/logs`. Everything
/// outside is `NotFound`.
#[derive(Default)]
pub struct FakeFiles {
    disk: Mutex<Disk>,
}

#[derive(Default)]
struct Disk {
    files: BTreeMap<String, (Vec<u8>, UnixMs)>,
    full: bool,
    writes: UnixMs,
}

pub(crate) fn dirs() -> Dirs {
    Dirs {
        data: "/data".into(),
        cache: "/cache".into(),
        logs: "/logs".into(),
    }
}

fn missing(path: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("there is no {path}"))
}

/// With `/` between the parts, when it lies inside the app's folders.
fn inside(path: &str) -> Result<String, CoreError> {
    let path = path.replace('\\', "/");
    let path = path.trim_end_matches('/');
    let Dirs { data, cache, logs } = dirs();
    let below = |folder: &String| path == folder || path.starts_with(&format!("{folder}/"));
    if [data, cache, logs].iter().any(below) && path.split('/').all(|part| part != "..") {
        Ok(path.into())
    } else {
        Err(missing(path))
    }
}

impl Disk {
    /// Every write is a millisecond later than the one before.
    fn put(&mut self, path: String, bytes: Vec<u8>) -> Result<(), CoreError> {
        if self.full {
            return Err(CoreError::new(ErrorCode::StorageFull, "the disk is full"));
        }
        self.writes += 1;
        self.files.insert(path, (bytes, START + self.writes));
        Ok(())
    }

    fn get(&self, path: &str) -> Result<&Vec<u8>, CoreError> {
        let file = self.files.get(&inside(path)?);
        file.map(|(bytes, _)| bytes).ok_or_else(|| missing(path))
    }

    fn list(&self, folder: &str) -> Result<Vec<FileInfo>, CoreError> {
        let start = inside(folder)? + "/";
        let mut found: BTreeMap<String, FileInfo> = BTreeMap::new();
        for (path, (bytes, modified_at)) in &self.files {
            let Some(rest) = path.strip_prefix(&start) else {
                continue;
            };
            let (name, folder) = rest.split_once('/').map_or((rest, false), |(name, _)| (name, true));
            let info = FileInfo {
                name: name.into(),
                folder,
                bytes: if folder { 0 } else { bytes.len() as u64 },
                modified_at: *modified_at,
            };
            found
                .entry(name.into())
                .and_modify(|old| old.modified_at = old.modified_at.max(*modified_at))
                .or_insert(info);
        }
        Ok(found.into_values().collect())
    }
}

impl FakeFiles {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// While it is full, every write ends with `StorageFull` and changes nothing.
    pub fn fill_up(&self, on: bool) {
        lock(&self.disk).full = on;
    }

    /// The paths of all files, for comparing.
    pub fn paths(&self) -> Vec<String> {
        lock(&self.disk).files.keys().cloned().collect()
    }
}

impl Files for FakeFiles {
    fn read<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        now(lock(&self.disk).get(path).cloned())
    }

    fn read_at<'a>(&'a self, path: &'a str, start: u64, len: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        now(lock(&self.disk).get(path).map(|bytes| {
            let start = usize::try_from(start).unwrap_or(usize::MAX).min(bytes.len());
            let end = start.saturating_add(len as usize).min(bytes.len());
            bytes[start..end].to_vec()
        }))
    }

    fn write<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        now(inside(path).and_then(|path| lock(&self.disk).put(path, bytes)))
    }

    fn append<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<u64, CoreError>> {
        now(inside(path).and_then(|path| {
            let mut disk = lock(&self.disk);
            let mut whole = disk.files.get(&path).map(|(old, _)| old.clone()).unwrap_or_default();
            whole.extend(bytes);
            let length = whole.len() as u64;
            disk.put(path, whole).map(|()| length)
        }))
    }

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        now(inside(from).and_then(|from| {
            let to = inside(to)?;
            let mut disk = lock(&self.disk);
            let moved: Vec<String> = disk.below(&from);
            if moved.is_empty() {
                return Err(missing(&from));
            }
            for path in moved {
                if let Some(file) = disk.files.remove(&path) {
                    disk.files.insert(format!("{to}{}", &path[from.len()..]), file);
                }
            }
            Ok(())
        }))
    }

    fn remove<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        now(inside(path).and_then(|path| {
            let mut disk = lock(&self.disk);
            let gone = disk.below(&path);
            if gone.is_empty() {
                return Err(missing(&path));
            }
            disk.files.retain(|path, _| !gone.contains(path));
            Ok(())
        }))
    }

    fn list<'a>(&'a self, folder: &'a str) -> BoxFut<'a, Result<Vec<FileInfo>, CoreError>> {
        now(lock(&self.disk).list(folder))
    }
}

impl Disk {
    /// The file with this path, or all files in the folder with this path.
    fn below(&self, path: &str) -> Vec<String> {
        let inside = |file: &&String| {
            file.strip_prefix(path)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        self.files.keys().filter(inside).cloned().collect()
    }
}
