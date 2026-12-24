//! File bookkeeping and least-recently-used trimming.

use std::collections::BTreeSet;
use std::sync::Arc;

use au_contracts::error::ErrorCode;
use au_contracts::ids::UnixMs;

use super::{Inner, Tracked, lock};

/// Keeps a cached file alive while it is read or written.
pub(super) struct UseGuard {
    inner: Arc<Inner>,
    path: String,
}

impl UseGuard {
    pub(super) fn touch(&self, bytes: u64) {
        let now = self.inner.rt.unix_ms();
        let mut state = lock(&self.inner.state);
        let entry = state.files.entry(self.path.clone()).or_insert_with(|| Tracked {
            bytes,
            last_used: now,
            active: 1,
            deleting: false,
        });
        entry.bytes = bytes;
        entry.last_used = now;
    }
}

impl Drop for UseGuard {
    fn drop(&mut self) {
        let mut state = lock(&self.inner.state);
        if let Some(entry) = state.files.get_mut(&self.path) {
            entry.active = entry.active.saturating_sub(1);
        }
    }
}

impl Inner {
    pub(super) fn begin_use(self: &Arc<Self>, path: &str) -> Option<UseGuard> {
        let now = self.rt.unix_ms();
        let mut state = lock(&self.state);
        let entry = state.files.entry(path.to_string()).or_insert_with(|| Tracked {
            bytes: 0,
            last_used: now,
            active: 0,
            deleting: false,
        });
        if entry.deleting {
            return None;
        }
        entry.active = entry.active.saturating_add(1);
        drop(state);
        Some(UseGuard {
            inner: self.clone(),
            path: path.to_string(),
        })
    }

    pub(super) async fn store_file(self: &Arc<Self>, path: &str, bytes: &[u8]) -> bool {
        let Some(guard) = self.begin_use(path) else {
            return false;
        };
        match self.files.write(path, bytes.to_vec()).await {
            Ok(()) => {
                guard.touch(bytes.len() as u64);
                true
            }
            Err(_) => false,
        }
    }

    pub(super) async fn store_index(&self, path: &str, hash: &str) {
        if self.files.write(path, hash.as_bytes().to_vec()).await.is_err() {
            tracing::debug!("cover cache index write failed");
        }
    }

    pub(super) async fn discard(self: &Arc<Self>, path: &str) {
        let proceed = {
            let mut state = lock(&self.state);
            match state.files.get_mut(path) {
                Some(entry) if entry.active > 0 || entry.deleting => false,
                Some(entry) => {
                    entry.deleting = true;
                    true
                }
                None => false,
            }
        };
        if !proceed {
            return;
        }
        let removed = self.files.remove(path).await;
        let mut state = lock(&self.state);
        match removed {
            Ok(()) => {
                state.files.remove(path);
            }
            Err(error) if error.code == ErrorCode::NotFound => {
                state.files.remove(path);
            }
            Err(_) => {
                if let Some(entry) = state.files.get_mut(path) {
                    entry.deleting = false;
                }
            }
        }
    }
}

pub(super) async fn trim_covers(inner: Arc<Inner>, max_bytes: u64) {
    let Ok(list) = inner.files.list(&inner.dir).await else {
        return;
    };
    let present: BTreeSet<String> = list
        .iter()
        .filter(|info| !info.folder && is_picture_name(&info.name))
        .map(|info| inner.path(&info.name))
        .collect();
    {
        let mut state = lock(&inner.state);
        for info in &list {
            if info.folder || !is_picture_name(&info.name) {
                continue;
            }
            let path = inner.path(&info.name);
            match state.files.get_mut(&path) {
                Some(entry) => {
                    entry.bytes = info.bytes;
                    if info.modified_at > entry.last_used {
                        entry.last_used = info.modified_at;
                    }
                }
                None => {
                    state.files.insert(
                        path,
                        Tracked {
                            bytes: info.bytes,
                            last_used: info.modified_at,
                            active: 0,
                            deleting: false,
                        },
                    );
                }
            }
        }
        state
            .files
            .retain(|path, entry| entry.active > 0 || entry.deleting || present.contains(path));
    }
    loop {
        let victim = {
            let state = lock(&inner.state);
            let total: u64 = state
                .files
                .values()
                .filter(|entry| !entry.deleting)
                .map(|entry| entry.bytes)
                .sum();
            if total <= max_bytes {
                break;
            }
            let mut best: Option<(UnixMs, &String)> = None;
            for (path, entry) in &state.files {
                if entry.active > 0 || entry.deleting {
                    continue;
                }
                let better = match &best {
                    None => true,
                    Some((used, name)) => {
                        entry.last_used < *used || (entry.last_used == *used && path < *name)
                    }
                };
                if better {
                    best = Some((entry.last_used, path));
                }
            }
            best.map(|(_, path)| path.clone())
        };
        let Some(path) = victim else {
            break;
        };
        let marked = {
            let mut state = lock(&inner.state);
            match state.files.get_mut(&path) {
                Some(entry) if entry.active == 0 && !entry.deleting => {
                    entry.deleting = true;
                    true
                }
                _ => false,
            }
        };
        if !marked {
            continue;
        }
        let removed = inner.files.remove(&path).await;
        let mut state = lock(&inner.state);
        match removed {
            Ok(()) => {
                state.files.remove(&path);
            }
            Err(error) if error.code == ErrorCode::NotFound => {
                state.files.remove(&path);
            }
            Err(_) => {
                if let Some(entry) = state.files.get_mut(&path) {
                    entry.deleting = false;
                }
                break;
            }
        }
        let removed_buckets: Vec<(i64, u32)> = state
            .buckets
            .iter()
            .filter(|(_, hash)| inner.image_path(hash, "jpg") == path)
            .map(|(key, _)| *key)
            .collect();
        for key in removed_buckets {
            state.buckets.remove(&key);
            state.bucket_absent.insert(key);
        }
        let removed_origins: Vec<i64> = state
            .origins
            .iter()
            .filter(|(_, hash)| inner.image_path(hash, "orig") == path)
            .map(|(id, _)| *id)
            .collect();
        for id in removed_origins {
            state.origins.remove(&id);
            state.origin_absent.insert(id);
        }
    }
}

fn is_picture_name(name: &str) -> bool {
    name.ends_with(".jpg") || name.ends_with(".orig")
}
