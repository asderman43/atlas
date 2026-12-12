//! A global allocator wrapper that counts: allocations, frees, bytes
//! allocated and the bytes live, process-wide. Relaxed atomics, two per
//! call: cheap, but every thread touches the same counters, so it is only in
//! the game's `perf` builds.
//!
//! ```ignore
//! #[global_allocator]
//! static GLOBAL: atlas_perf::alloc::Counting<mimalloc::MiMalloc> = atlas_perf::alloc::Counting(mimalloc::MiMalloc);
//! ```

use std::{
    alloc::{GlobalAlloc, Layout},
    sync::atomic::{AtomicI64, AtomicU64, Ordering::Relaxed},
};

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static FREES: AtomicU64 = AtomicU64::new(0);
static ALLOCATED: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicI64 = AtomicI64::new(0);

/// Counts every call to the allocator it wraps.
pub struct Counting<A>(pub A);

/// The counters since the process started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Allocations (a reallocation counts as one), and frees.
    pub allocs: u64,
    pub frees: u64,
    /// Bytes handed out, all told (a growing reallocation counts its growth).
    pub allocated: u64,
    /// Bytes handed out and not freed.
    pub live: i64,
}

impl Counts {
    /// What happened between `earlier` and `self`.
    pub fn since(self, earlier: Counts) -> Counts {
        Counts {
            allocs: self.allocs - earlier.allocs,
            frees: self.frees - earlier.frees,
            allocated: self.allocated - earlier.allocated,
            live: self.live - earlier.live,
        }
    }
}

/// The counters now. All zero unless a [`Counting`] allocator is the
/// global one.
pub fn counts() -> Counts {
    Counts { allocs: ALLOCS.load(Relaxed), frees: FREES.load(Relaxed), allocated: ALLOCATED.load(Relaxed), live: LIVE.load(Relaxed) }
}

fn grew(bytes: usize) {
    ALLOCS.fetch_add(1, Relaxed);
    ALLOCATED.fetch_add(bytes as u64, Relaxed);
    LIVE.fetch_add(bytes as i64, Relaxed);
}

unsafe impl<A: GlobalAlloc> GlobalAlloc for Counting<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { self.0.alloc(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { self.0.alloc_zeroed(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { self.0.dealloc(ptr, layout) };
        FREES.fetch_add(1, Relaxed);
        LIVE.fetch_sub(layout.size() as i64, Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { self.0.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            ALLOCS.fetch_add(1, Relaxed);
            ALLOCATED.fetch_add(new_size.saturating_sub(layout.size()) as u64, Relaxed);
            LIVE.fetch_add(new_size as i64 - layout.size() as i64, Relaxed);
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_what_it_wraps() {
        let a = Counting(std::alloc::System);
        let before = counts();
        unsafe {
            let layout = Layout::from_size_align(1000, 8).unwrap();
            let p = a.alloc(layout);
            let p = a.realloc(p, layout, 3000);
            a.dealloc(p, Layout::from_size_align(3000, 8).unwrap());
        }
        let d = counts().since(before);
        assert_eq!((d.allocs, d.frees, d.allocated, d.live), (2, 1, 3000, 0));
    }
}
