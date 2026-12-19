use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stats {
    pub(crate) allocations: usize,
    pub(crate) reallocations: usize,
    pub(crate) requested: usize,
    pub(crate) live_delta: i64,
    pub(crate) peak_delta: i64,
}
thread_local! {
    static ACTIVE: Cell<Option<Stats>> = const { Cell::new(None) };
}
fn record(new: usize, old: usize, allocation: bool, reallocation: bool) {
    let _ = ACTIVE.try_with(|active| {
        if let Some(mut s) = active.get() {
            s.allocations += usize::from(allocation);
            s.reallocations += usize::from(reallocation);
            s.requested += new;
            s.live_delta += new as i64 - old as i64;
            s.peak_delta = s.peak_delta.max(s.live_delta);
            active.set(Some(s));
        }
    });
}
struct Meter;
#[global_allocator]
static ALLOCATOR: Meter = Meter;

unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() { record(layout.size(), 0, true, false); }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() { record(layout.size(), 0, true, false); }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        record(0, layout.size(), false, false);
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, size) };
        if !next.is_null() { record(size, layout.size(), false, true); }
        next
    }
}

pub(crate) fn measure(f: impl FnOnce()) -> Stats {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) { ACTIVE.set(None); }
    }
    assert!(ACTIVE.replace(Some(Stats::default())).is_none());
    let _reset = Reset;
    f();
    ACTIVE.get().unwrap()
}
