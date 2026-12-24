//! Experiment two. Only one thread runs in this Boa child. Count net live Rust
//! allocations, including backing stores the collector doesn't know about.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    ptr,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

#[global_allocator]
static ALLOCATOR: Counter = Counter;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);

struct Counter;

pub fn arm() {
    LIMIT.store(LIVE.load(Relaxed) + (16 << 20), Relaxed);
}

pub fn disarm() {
    LIMIT.store(usize::MAX, Relaxed);
}

// SAFETY: successful requests are forwarded unchanged to System. GlobalAlloc's
// default realloc implementation charges both blocks while both are live.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if LIVE.fetch_add(layout.size(), Relaxed) > LIMIT.load(Relaxed).saturating_sub(layout.size())
            || layout.size() > LIMIT.load(Relaxed)
        {
            LIVE.fetch_sub(layout.size(), Relaxed);
            return ptr::null_mut();
        }
        // SAFETY: the caller provides the nonzero, valid layout required by GlobalAlloc.
        let p = unsafe { System.alloc(layout) };
        if p.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        // SAFETY: p was obtained from System with this layout.
        unsafe { System.dealloc(p, layout) };
        LIVE.fetch_sub(layout.size(), Relaxed);
    }
}
