//! Decoded covers, kept for the whole app.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use au_contracts::ids::CoverId;
use gpui_kit::{App, Global, RenderImage, Window};

/// How much decoded cover data is kept before the oldest covers go.
const LIMIT: usize = 96 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct CacheKey {
    pub id: CoverId,
    pub px: u32,
}

struct Entry {
    image: Arc<RenderImage>,
    bytes: usize,
    tick: u64,
}

#[derive(Default)]
struct CoverCache {
    entries: HashMap<CacheKey, Entry>,
    /// Least recently used first.
    order: BTreeMap<u64, CacheKey>,
    used: usize,
    tick: u64,
}

impl Global for CoverCache {}

/// A decoded cover, marked as the most recently used one.
pub(super) fn get(cx: &mut App, key: CacheKey) -> Option<Arc<RenderImage>> {
    cx.default_global::<CoverCache>().get(key)
}

/// Keeps a decoded cover and gives back the covers that no longer fit. Their textures are released.
pub(super) fn insert(
    cx: &mut App,
    mut window: Option<&mut Window>,
    key: CacheKey,
    image: Arc<RenderImage>,
) -> Arc<RenderImage> {
    let (stored, evicted) = cx.default_global::<CoverCache>().put(key, image);
    for old in evicted {
        cx.drop_image(old, window.as_deref_mut());
    }
    stored
}

impl CoverCache {
    fn get(&mut self, key: CacheKey) -> Option<Arc<RenderImage>> {
        self.tick += 1;
        let tick = self.tick;
        let (image, old_tick) = {
            let entry = self.entries.get_mut(&key)?;
            let old_tick = entry.tick;
            entry.tick = tick;
            (entry.image.clone(), old_tick)
        };
        self.order.remove(&old_tick);
        self.order.insert(tick, key);
        Some(image)
    }

    fn put(&mut self, key: CacheKey, image: Arc<RenderImage>) -> (Arc<RenderImage>, Vec<Arc<RenderImage>>) {
        self.tick += 1;
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(&key) {
            let old_tick = entry.tick;
            entry.tick = tick;
            let stored = entry.image.clone();
            self.order.remove(&old_tick);
            self.order.insert(tick, key);
            return (stored, Vec::new());
        }
        let bytes = bytes_of(&image);
        self.entries.insert(
            key,
            Entry {
                image: image.clone(),
                bytes,
                tick,
            },
        );
        self.order.insert(tick, key);
        self.used += bytes;
        let mut evicted = Vec::new();
        while self.used > LIMIT && self.entries.len() > 1 {
            let Some((&old_tick, &old_key)) = self.order.iter().next() else {
                break;
            };
            self.order.remove(&old_tick);
            if let Some(old) = self.entries.remove(&old_key) {
                self.used = self.used.saturating_sub(old.bytes);
                evicted.push(old.image);
            }
        }
        (image, evicted)
    }
}

fn bytes_of(image: &RenderImage) -> usize {
    let size = image.size(0);
    let width = size.width.0.max(0) as usize;
    let height = size.height.0.max(0) as usize;
    width * height * 4 * image.frame_count().max(1)
}
