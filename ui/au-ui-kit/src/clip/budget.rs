//! One ledger per app, including work in flight and frames still referenced by a renderer.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

use gpui_kit::{App, Global, RenderImage};

const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Default)]
pub(super) struct Budget(Rc<Ledger>);

impl Global for Budget {}

#[derive(Default)]
struct Ledger {
    used: Arc<AtomicUsize>,
    frames: RefCell<Vec<(Weak<RenderImage>, Permit)>>,
}

/// A cancelled task can still be finishing a decode off the UI thread.
pub(super) struct Permit {
    used: Arc<AtomicUsize>,
    bytes: usize,
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.used.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

impl Budget {
    fn used(&self) -> usize {
        self.0.frames.borrow_mut().retain(|(image, _)| image.strong_count() > 0);
        self.0.used.load(Ordering::Relaxed)
    }

    pub fn reserve(&self, bytes: usize) -> Option<Permit> {
        // Only the foreground makes reservations. Background tasks may release them.
        if self.used() + bytes > LIMIT {
            return None;
        }
        let used = self.0.used.clone();
        used.fetch_add(bytes, Ordering::Relaxed);
        Some(Permit { used, bytes })
    }

    pub fn track(&self, image: &Arc<RenderImage>, permit: Permit) {
        self.0.frames.borrow_mut().push((Arc::downgrade(image), permit));
    }
}

/// Bytes charged to live frames, outstanding decodes and persistent WebP canvases.
pub fn decoded_bytes(cx: &App) -> usize {
    cx.try_global::<Budget>().map_or(0, Budget::used)
}
