//! One ledger per app, including work in flight and frames still referenced by a renderer.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

use gpui_kit::{App, AsyncApp, Global, RenderImage};

const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Default)]
pub(super) struct Budget(Rc<Ledger>);

impl Global for Budget {}

#[derive(Default)]
struct Ledger {
    used: Arc<AtomicUsize>,
    demand: Cell<u64>,
    frames: RefCell<Vec<(Weak<RenderImage>, Permit)>>,
    retired: RefCell<Vec<Arc<RenderImage>>>,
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
    /// Sum the sizes of one frame from every visible clip. A fast decoder must
    /// leave space for slower ones that have yet to deliver their first frame.
    pub fn resize(&self, old: usize, new: usize) {
        let demand = &self.0.demand;
        demand.set(demand.get() - old as u64 + new as u64);
    }

    pub fn capacity(&self) -> usize {
        (LIMIT as u64 / self.0.demand.get().max(1)).clamp(2, 9) as usize
    }

    fn used(&self) -> usize {
        self.0.frames.borrow_mut().retain(|(image, _)| image.strong_count() > 0);
        self.0.used.load(Ordering::Relaxed)
    }

    pub fn retire(&self, image: Arc<RenderImage>, cx: &AsyncApp) {
        self.0.retired.borrow_mut().push(image);
        // The app may already be borrowed during paint or view teardown.
        if self.0.retired.borrow().len() == 1 {
            let budget = self.clone();
            cx.spawn(async move |cx| budget.drain(cx)).detach();
        }
    }

    fn drain(&self, cx: &AsyncApp) {
        let images = std::mem::take(&mut *self.0.retired.borrow_mut());
        if !images.is_empty() {
            cx.update(|cx| {
                for image in images {
                    cx.drop_image(image, None);
                }
            });
        }
    }

    pub fn reserve(&self, bytes: usize, cx: &AsyncApp) -> Option<Permit> {
        // A refill can run before the scheduled texture return.
        self.drain(cx);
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
