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

// Called only by the guarded, single-threaded allocator control. Exercise the
// real allocation path without asking an infallible Rust container to grow.
pub fn verify_boundary() -> bool {
    let Ok(full) = Layout::from_size_align(16 << 20, 8) else {
        return false;
    };
    let byte = Layout::new::<u8>();
    let base = LIVE.load(Relaxed);
    arm();
    // SAFETY: both layouts are valid and nonempty. Each successful allocation
    // is returned to the same allocator exactly once with its original layout.
    let exact = unsafe {
        let block = ALLOCATOR.alloc(full);
        let overflow = ALLOCATOR.alloc(byte);
        if !overflow.is_null() {
            ALLOCATOR.dealloc(overflow, byte);
        }
        if !block.is_null() {
            ALLOCATOR.dealloc(block, full);
        }
        !block.is_null() && overflow.is_null()
    };
    disarm();
    exact && LIVE.load(Relaxed) == base
}

// SAFETY: successful requests are forwarded unchanged to System. GlobalAlloc's
// default realloc implementation charges both blocks while both are live.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let previous = LIVE.fetch_add(layout.size(), Relaxed);
        let limit = LIMIT.load(Relaxed);
        if previous.checked_add(layout.size()).is_none_or(|total| total > limit) {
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
