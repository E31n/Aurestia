//! Decoded covers, kept for the whole app.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::Arc;

use au_contracts::ids::CoverId;
use gpui_kit::{App, Global, RenderImage};

/// Each kind of image has its own budget, so rotating never pushes
/// the original covers out of the cache.
pub(super) trait Key: Clone + Eq + Hash + 'static {
    const LIMIT: usize;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct CacheKey {
    pub id: CoverId,
    pub px: u32,
}

impl Key for CacheKey {
    const LIMIT: usize = 40 * 1024 * 1024;
}

struct Entry {
    image: Arc<RenderImage>,
    bytes: usize,
    tick: u64,
}

struct ImageCache<K> {
    entries: HashMap<K, Entry>,
    /// Least recently used first.
    order: BTreeMap<u64, K>,
    used: usize,
    tick: u64,
}

impl<K> Default for ImageCache<K> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            order: BTreeMap::new(),
            used: 0,
            tick: 0,
        }
    }
}

impl<K: Key> Global for ImageCache<K> {}

/// A decoded cover, marked as the most recently used one.
pub(super) fn get<K: Key>(cx: &mut App, key: &K) -> Option<Arc<RenderImage>> {
    cx.default_global::<ImageCache<K>>().get(key)
}

/// Keeps a decoded cover and gives back the covers that no longer fit. Their textures are released.
pub(super) fn insert<K: Key>(cx: &mut App, key: K, image: Arc<RenderImage>) -> Arc<RenderImage> {
    let (stored, evicted) = cx.default_global::<ImageCache<K>>().put(key, image);
    if !evicted.is_empty() {
        for old in evicted {
            cx.drop_image(old, None);
        }
        // A view that is not drawn anew would go on showing the place where it was.
        cx.refresh_windows();
    }
    stored
}

impl<K: Key> ImageCache<K> {
    fn get(&mut self, key: &K) -> Option<Arc<RenderImage>> {
        self.tick += 1;
        let tick = self.tick;
        let (image, old_tick) = {
            let entry = self.entries.get_mut(key)?;
            let old_tick = entry.tick;
            entry.tick = tick;
            (entry.image.clone(), old_tick)
        };
        self.order.remove(&old_tick);
        self.order.insert(tick, key.clone());
        Some(image)
    }

    fn put(&mut self, key: K, image: Arc<RenderImage>) -> (Arc<RenderImage>, Vec<Arc<RenderImage>>) {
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
            key.clone(),
            Entry {
                image: image.clone(),
                bytes,
                tick,
            },
        );
        self.order.insert(tick, key);
        self.used += bytes;
        let mut evicted = Vec::new();
        while self.used > K::LIMIT && self.entries.len() > 1 {
            let Some((_, old_key)) = self.order.pop_first() else {
                break;
            };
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
