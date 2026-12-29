//! Link against the same rlib as the release CLI. Never time this executable.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[derive(Default)]
struct Counts {
    bins: [AtomicUsize; 8],
    bytes: AtomicUsize,
    resized: AtomicUsize,
    live: AtomicUsize,
    peak: AtomicUsize,
}

impl Counts {
    fn record(&self, n: usize, old: usize) {
        let bin = match n {
            0..=16 => 0,
            17..=32 => 1,
            33..=64 => 2,
            65..=128 => 3,
            129..=256 => 4,
            257..=512 => 5,
            513..=1024 => 6,
            _ => 7,
        };
        self.bins[bin].fetch_add(1, Relaxed);
        self.bytes.fetch_add(n, Relaxed);
        if old != 0 {
            self.resized.fetch_add(1, Relaxed);
        }
        let delta = n.wrapping_sub(old);
        let now = self.live.fetch_add(delta, Relaxed).wrapping_add(delta);
        if now > self.peak.load(Relaxed) {
            self.peak.fetch_max(now, Relaxed);
        }
        #[cfg(sample_requests)]
        sampling::sample(n);
    }
    fn release(&self, n: usize) {
        self.live.fetch_sub(n, Relaxed);
    }
}

#[global_allocator]
static COUNTS: Counts = Counts {
    bins: [const { AtomicUsize::new(0) }; 8],
    bytes: AtomicUsize::new(0),
    resized: AtomicUsize::new(0),
    live: AtomicUsize::new(0),
    peak: AtomicUsize::new(0),
};

// All pointers and layouts are forwarded unchanged. The hooks use only
// stack space and atomics, including when the system allocator fails.
unsafe impl GlobalAlloc for Counts {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(l) };
        if !ptr.is_null() {
            self.record(l.size(), 0);
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(l) };
        if !ptr.is_null() {
            self.record(l.size(), 0);
        }
        ptr
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        self.release(l.size());
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(p, l, n) };
        if !ptr.is_null() {
            self.record(n, l.size());
        }
        ptr
    }
}

fn main() {
    #[cfg(sample_requests)]
    let _file = sampling::start();
    actionc::cli::actionc_main();
    #[cfg(sample_requests)]
    sampling::stop();
    let bins = COUNTS.bins.each_ref().map(|n| n.load(Relaxed));
    let bytes = COUNTS.bytes.load(Relaxed);
    let resized = COUNTS.resized.load(Relaxed);
    let peak = COUNTS.peak.load(Relaxed);
    println!(
        "{{\"requests\":{},\"bytes\":{bytes},\"resizes\":{resized},\"peak\":{peak},\"bins\":{bins:?}}}",
        bins.iter().sum::<usize>()
    );
}

#[test]
fn accounting() {
    let c = Counts::default();
    let first = Layout::from_size_align(24, 8).unwrap();
    let big = Layout::from_size_align(104, 8).unwrap();
    let small = Layout::from_size_align(16, 8).unwrap();
    unsafe {
        let a = c.alloc(first);
        assert!(!a.is_null());
        let b = c.alloc_zeroed(first);
        assert!(!b.is_null());
        let a = c.realloc(a, first, big.size());
        assert!(!a.is_null());
        let a = c.realloc(a, big, small.size());
        assert!(!a.is_null());
        assert_eq!(c.live.load(Relaxed), 40);
        c.dealloc(a, small);
        c.dealloc(b, first);
    }
    assert_eq!(c.live.load(Relaxed), 0);
    assert_eq!(c.peak.load(Relaxed), 128);
    assert_eq!(c.bytes.load(Relaxed), 168);
    assert_eq!(c.resized.load(Relaxed), 2);
    assert_eq!(
        c.bins.each_ref().map(|n| n.load(Relaxed)),
        [1, 2, 0, 1, 0, 0, 0, 0]
    );
}

#[cfg(sample_requests)]
mod sampling {
    use super::*;
    use std::{ffi::c_void, fs::File, os::fd::AsRawFd, sync::atomic::AtomicI32};
    static FILE: AtomicI32 = AtomicI32::new(-1);
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" {
        fn backtrace(buf: *mut *mut c_void, n: i32) -> i32;
        fn write(fd: i32, buf: *const c_void, n: usize) -> isize;
        fn _dyld_get_image_vmaddr_slide(n: u32) -> isize;
    }

    pub fn start() -> File {
        let f = File::create(std::env::var_os("STACKS").unwrap()).unwrap();
        let slide = unsafe { _dyld_get_image_vmaddr_slide(0) };
        use std::io::Write;
        (&f).write_all(&slide.to_ne_bytes()).unwrap();
        FILE.store(f.as_raw_fd(), Relaxed);
        f
    }

    pub fn stop() {
        FILE.store(-1, Relaxed);
    }
    pub fn sample(n: usize) {
        let mut k = SERIAL.fetch_add(1, Relaxed) + 1;
        k = (k ^ (k >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        k = (k ^ (k >> 27)).wrapping_mul(0x94d049bb133111eb);
        if (k ^ (k >> 31)) & 1023 == 0 {
            capture(n);
        }
    }

    #[inline(never)]
    fn capture(n: usize) {
        let fd = FILE.load(Relaxed);
        if fd < 0 {
            return;
        }
        let mut buf = [0usize; 50];
        buf[0] = n;
        // macOS, 64-bit. One fixed-size record, no Rust I/O inside the hook.
        unsafe {
            buf[1] = backtrace(buf[2..].as_mut_ptr().cast(), 48) as usize;
            let size = std::mem::size_of_val(&buf);
            if write(fd, buf.as_ptr().cast(), size) != size as isize {
                std::process::abort()
            }
        }
    }
}
