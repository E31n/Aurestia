//! Remove stale indices and only those content hashes no other cover uses.

use au_contracts::ids::CoverId;
use std::collections::BTreeSet;

use super::{BUCKETS, Covers, Tracked, lock, parse_hash};

impl Covers {
    /// Keep newly allocated IDs, shared content and pictures being read.
    /// Abort on an unreadable index, since it could reference any file.
    pub async fn prune(&self, highest: i64, used: &BTreeSet<CoverId>) {
        let inner = &self.inner;
        let keep = |id| id > highest || used.contains(&CoverId(id));
        let Ok(files) = inner.files.list(&inner.dir).await else {
            return;
        };
        let Ok(indices) = inner.files.list(&inner.path("index")).await else {
            return;
        };
        let mut live = BTreeSet::new();
        let mut stale = Vec::new();
        for info in indices {
            if info.folder {
                continue;
            }
            let Some((id, kind)) = info.name.split_once('.') else {
                continue;
            };
            let Ok(id) = id.parse::<i64>() else { continue };
            let extension = if kind == "orig" {
                "orig"
            } else if kind.parse::<u32>().is_ok_and(|px| BUCKETS.contains(&px)) {
                "jpg"
            } else {
                continue;
            };
            let index = inner.index_path(&info.name);
            if keep(id) {
                let Ok(data) = inner.files.read(&index).await else {
                    return;
                };
                if let Some(hash) = parse_hash(&data) {
                    live.insert(inner.image_path(&hash, extension));
                }
            } else {
                stale.push(index);
            }
        }

        // New writes publish the hash and index together. Lock only for the
        // deletion pass, and include covers published during the directory walk.
        let _guard = inner.publishing.write().await;
        {
            let mut state = lock(&inner.state);
            state.origins.retain(|id, _| keep(*id));
            state.buckets.retain(|(id, _), _| keep(*id));
            state.missing.retain(|id, _| keep(*id));
            state.origin_absent.retain(|id| keep(*id));
            state.bucket_absent.retain(|(id, _)| keep(*id));
            live.extend(state.origins.values().map(|hash| inner.image_path(hash, "orig")));
            live.extend(state.buckets.values().map(|hash| inner.image_path(hash, "jpg")));
        }
        for index in stale {
            let _ = inner.files.remove(&index).await;
        }
        for file in files {
            if file.folder {
                continue;
            }
            let Some((hash, ext)) = file.name.split_once('.') else {
                continue;
            };
            if !matches!(ext, "orig" | "jpg") || hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
                continue;
            }
            let path = inner.path(&file.name);
            if live.contains(&path) {
                continue;
            }
            lock(&inner.state).files.entry(path.clone()).or_insert(Tracked {
                active: 0,
                deleting: false,
                bytes: file.bytes,
                last_used: file.modified_at,
            });
            inner.discard(&path).await;
        }
    }
}
