//! The engine caches pictures on disk. By default only visible views own
//! decoded pixels. Optional bounded caches speed up scrolling back.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::{Arc, Weak};

use au_contracts::ids::CoverId;
use gpui_kit::{App, Global, RenderImage};

/// Each kind of image has its own budget, so rotating never pushes
/// the original covers out of the cache.
pub(super) trait Key: Clone + Eq + Hash + 'static {
    /// For images that no element shows. The others are held by their elements, and always stay.
    const LIMIT: usize;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct CacheKey {
    pub id: CoverId,
    pub px: u32,
}

impl Key for CacheKey {
    /// The rows above a page of large covers, so that scrolling back does not read them again.
    const LIMIT: usize = 12 * 1024 * 1024;
}

struct Entry {
    image: Arc<RenderImage>,
    bytes: usize,
    tick: u64,
}

struct ImageCache<K> {
    retain_idle: bool,
    /// Share visible images without extending their lifetime in disk-only mode.
    live: HashMap<K, Weak<RenderImage>>,
    entries: HashMap<K, Entry>,
    /// Least recently used first.
    order: BTreeMap<u64, K>,
    tick: u64,
}

impl<K> Default for ImageCache<K> {
    fn default() -> Self {
        Self {
            retain_idle: false,
            live: HashMap::new(),
            entries: HashMap::new(),
            order: BTreeMap::new(),
            tick: 0,
        }
    }
}

impl<K: Key> Global for ImageCache<K> {}

pub(super) fn set_retention<K: Key>(cx: &mut App, enabled: bool) {
    let cache = cx.default_global::<ImageCache<K>>();
    if cache.retain_idle == enabled {
        return;
    }
    cache.retain_idle = enabled;
    if enabled {
        for (key, weak) in std::mem::take(&mut cache.live) {
            if let Some(image) = weak.upgrade() {
                cache.put(key, image);
            }
        }
    } else {
        // Transfer only live references. Never evict a texture another window is displaying.
        cache.order.clear();
        let mut retired = Vec::new();
        for (key, entry) in std::mem::take(&mut cache.entries) {
            if Arc::strong_count(&entry.image) == 1 {
                retired.push(entry.image);
            } else {
                cache.live.insert(key, Arc::downgrade(&entry.image));
            }
        }
        for old in retired {
            cx.drop_image(old, None);
        }
    }
}

/// A decoded cover, marked as the most recently used one.
pub(super) fn get<K: Key>(cx: &mut App, key: &K) -> Option<Arc<RenderImage>> {
    cx.default_global::<ImageCache<K>>().get(key)
}

/// Keeps a decoded cover. Of those that nobody shows the oldest go when there are too many.
pub(super) fn insert<K: Key>(cx: &mut App, key: K, image: Arc<RenderImage>) -> Arc<RenderImage> {
    let stored = cx.default_global::<ImageCache<K>>().put(key, image);
    fit::<K>(cx);
    stored
}

/// An element that showed it is gone, and the texture with it, unless another one shows it. The cover itself can stay
/// here: when it is shown again, it is there in the same frame.
pub(super) fn leave<K: Key>(image: Option<Arc<RenderImage>>, cx: &mut App) {
    if let Some(image) = image {
        cx.drop_image(image, None);
        fit::<K>(cx);
    }
}

fn fit<K: Key>(cx: &mut App) {
    trim::<K>(cx, K::LIMIT);
}

pub(super) fn trim<K: Key>(cx: &mut App, budget: usize) {
    // Where one is still on screen, its texture stays until it is not: see tests/textures.rs.
    for old in cx.default_global::<ImageCache<K>>().surplus(budget) {
        cx.drop_image(old, None);
    }
}

impl<K: Key> ImageCache<K> {
    fn get(&mut self, key: &K) -> Option<Arc<RenderImage>> {
        if !self.retain_idle {
            return self.live.get(key)?.upgrade();
        }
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

    fn put(&mut self, key: K, image: Arc<RenderImage>) -> Arc<RenderImage> {
        if let Some(stored) = self.get(&key) {
            return stored;
        }
        if !self.retain_idle {
            self.live.retain(|_, weak| weak.strong_count() > 0);
            self.live.insert(key, Arc::downgrade(&image));
            return image;
        }
        self.tick += 1;
        let entry = Entry {
            image: image.clone(),
            bytes: bytes_of(&image),
            tick: self.tick,
        };
        self.entries.insert(key.clone(), entry);
        self.order.insert(self.tick, key);
        image
    }

    fn surplus(&mut self, budget: usize) -> Vec<Arc<RenderImage>> {
        let idle = |entry: &&Entry| Arc::strong_count(&entry.image) == 1;
        let mut used: usize = self.entries.values().filter(idle).map(|entry| entry.bytes).sum();
        if used <= budget {
            return Vec::new();
        }
        let mut gone = Vec::new();
        let oldest: Vec<_> = self.order.iter().map(|(tick, key)| (*tick, key.clone())).collect();
        for (tick, key) in oldest {
            if used <= budget {
                break;
            }
            if self.entries.get(&key).as_ref().is_some_and(idle)
                && let Some(old) = self.entries.remove(&key)
            {
                self.order.remove(&tick);
                used -= old.bytes;
                gone.push(old.image);
            }
        }
        gone
    }
}

fn bytes_of(image: &RenderImage) -> usize {
    let size = image.size(0);
    let width = size.width.0.max(0) as usize;
    let height = size.height.0.max(0) as usize;
    width * height * 4 * image.frame_count().max(1)
}

#[cfg(test)]
mod tests {
    use gpui_kit::TestAppContext;
    use image::{Frame, RgbaImage};

    use super::*;

    /// 1 MB each.
    fn picture() -> Arc<RenderImage> {
        Arc::new(RenderImage::new([Frame::new(RgbaImage::new(512, 512))]))
    }

    fn key(id: i64) -> CacheKey {
        CacheKey {
            id: CoverId(id),
            px: 512,
        }
    }

    #[gpui_kit::test]
    fn disk_only_shares_visible_pixels_and_releases_the_last_reference(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let visible = insert(cx, key(1), picture());
            assert!(Arc::ptr_eq(&visible, &get(cx, &key(1)).unwrap()));
            drop(visible);
            assert!(get(cx, &key(1)).is_none());
            set_retention::<CacheKey>(cx, true);
            let live = insert(cx, key(1), picture());
            insert(cx, key(2), picture());
            assert!(get(cx, &key(2)).is_some());
            set_retention::<CacheKey>(cx, false);
            assert!(get(cx, &key(2)).is_none());
            assert!(Arc::ptr_eq(&live, &get(cx, &key(1)).unwrap()));
            drop(live);
            assert!(get(cx, &key(1)).is_none());
        });
    }

    #[gpui_kit::test]
    fn tray_trim_keeps_the_mini_player_cover(cx: &mut TestAppContext) {
        cx.update(|cx| {
            set_retention::<CacheKey>(cx, true);
            let live = insert(cx, key(1), picture());
            insert(cx, key(2), picture());
            trim::<CacheKey>(cx, 0);
            assert!(get(cx, &key(2)).is_none());
            assert!(get(cx, &key(1)).is_some_and(|image| Arc::ptr_eq(&image, &live)));
            drop(live);
            trim::<CacheKey>(cx, 0);
            assert!(get(cx, &key(1)).is_none());
        });
    }

    #[gpui_kit::test]
    fn what_is_shown_stays_and_of_the_rest_only_the_last(cx: &mut TestAppContext) {
        let limit = (CacheKey::LIMIT >> 20) as i64;
        cx.update(|cx| {
            set_retention::<CacheKey>(cx, true);
            let shown: Vec<_> = (0..40).map(|id| insert(cx, key(id), picture())).collect();
            for id in 40..100 {
                insert(cx, key(id), picture());
            }
            fit::<CacheKey>(cx);
            assert!((0..40).all(|id| get(cx, &key(id)).is_some()), "all that is on screen");
            assert!((40..100 - limit).all(|id| get(cx, &key(id)).is_none()), "the oldest go");
            assert!(
                (100 - limit..100).all(|id| get(cx, &key(id)).is_some()),
                "the last ones stay"
            );
            for image in shown {
                leave::<CacheKey>(Some(image), cx);
            }
            assert_eq!(cx.default_global::<ImageCache<CacheKey>>().entries.len() as i64, limit);
            assert_eq!(cx.default_global::<ImageCache<CacheKey>>().order.len() as i64, limit);
        });
    }
}
