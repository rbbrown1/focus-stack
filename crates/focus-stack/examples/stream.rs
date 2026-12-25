//! Time and memory of the streaming API: N synthetic frames of W x H (default 15 frames of 4000 x 3000), each made on
//! the fly, handed over as 8-bit BGRA, aligned (ECC) and fused one at a time. Prints the time per frame and the peak
//! heap the stack used on top of the caller's own buffers (counted by a wrapping allocator).
//!   cargo run --release -p focus-stack --example stream -- [frames] [width] [height] [pmax|dmap|hybrid|hl]
#[path = "../tests/common/mod.rs"]
mod common;
use focus_stack::{FocusStack, Method, Options, Pass, PixelFormat, Rgb};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Count;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let n = NOW.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(n, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        NOW.fetch_sub(l.size(), Relaxed);
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            let n = NOW.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(n, Relaxed);
        }
        p
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            if new >= l.size() {
                let n = NOW.fetch_add(new - l.size(), Relaxed) + new - l.size();
                PEAK.fetch_max(n, Relaxed);
            } else {
                NOW.fetch_sub(l.size() - new, Relaxed);
            }
        }
        q
    }
}
#[global_allocator]
static A: Count = Count;
const MB: f64 = 1048576.0;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n: usize = a.first().map_or(15, |s| s.parse().unwrap());
    let w: usize = a.get(1).map_or(4000, |s| s.parse().unwrap());
    let h: usize = a.get(2).map_or(3000, |s| s.parse().unwrap());
    let method = match a.get(3).map(String::as_str) {
        Some("dmap") => Method::Dmap,
        Some("hybrid") => Method::Hybrid,
        Some("hl") => Method::Hl,
        _ => Method::Pmax,
    };
    println!(
        "{n} frames {w}x{h} ({:.1} MP), {method:?}, ECC alignment, {} threads",
        (w * h) as f64 / 1e6,
        rayon::current_num_threads()
    );
    let (sharp, depth) = common::scene(w, h, 3);
    // the caller's frames: BGRA8, made on the fly (a little drift and breathing per slice)
    let frame = |k: usize| -> Vec<u8> {
        let f = common::moved(
            &common::slice(&sharp, &depth, k, n),
            1.0 + 0.0015 * k as f64,
            0.8 * k as f64,
            -0.5 * k as f64,
        );
        let mut b = vec![0u8; w * h * 4];
        f.to_u8(&mut b, w * 4, PixelFormat::Bgra8, true);
        b
    };
    // everything the stack allocates is counted above this baseline (the scene generator's own buffers)
    let b0 = NOW.load(Relaxed);
    let mut st = FocusStack::new(w, h, Options { method, ..Default::default() }).unwrap();
    let (mut busy, mut peak_over) = (0.0, 0usize);
    let mut pass = 1;
    loop {
        for k in 0..n {
            let b = frame(k);
            let base = b0 + b.len(); // the caller's frame buffer is not the stack's
            PEAK.store(NOW.load(Relaxed), Relaxed);
            let t0 = Instant::now();
            st.add_u8(&b, w * 4, PixelFormat::Bgra8, true).unwrap();
            let dt = t0.elapsed().as_secs_f64();
            busy += dt;
            peak_over = peak_over.max(PEAK.load(Relaxed) - base);
            let held = NOW.load(Relaxed) - base;
            println!(
                "pass {pass} frame {k:>2}: {:>6.2} s   stack peak {:>6.0} MB, held after {:>6.0} MB",
                dt,
                (PEAK.load(Relaxed) - base) as f64 / MB,
                held as f64 / MB
            );
        }
        PEAK.store(NOW.load(Relaxed), Relaxed);
        let t0 = Instant::now();
        let p = st.end_pass().unwrap();
        busy += t0.elapsed().as_secs_f64();
        println!(
            "end of pass {pass}: {:.2} s, stack peak {:.0} MB",
            t0.elapsed().as_secs_f64(),
            (PEAK.load(Relaxed) - b0) as f64 / MB
        );
        peak_over = peak_over.max(PEAK.load(Relaxed) - b0);
        if p == Pass::Done {
            break;
        }
        pass += 1;
    }
    PEAK.store(NOW.load(Relaxed), Relaxed);
    let t0 = Instant::now();
    let out: Rgb = st.finish().unwrap();
    let mut b = vec![0u8; w * h * 4];
    out.to_u8(&mut b, w * 4, PixelFormat::Bgra8, true);
    busy += t0.elapsed().as_secs_f64();
    println!(
        "finish (result + BGRA8 copy): {:.2} s, peak {:.0} MB",
        t0.elapsed().as_secs_f64(),
        (PEAK.load(Relaxed) - b0) as f64 / MB
    );
    let mp = (w * h) as f64;
    println!(
        "TOTAL stacking time {busy:.1} s ({:.2} s per frame); peak heap of the stack while stacking (sums + one frame in the works; not the caller's buffers): {:.0} MB = {:.0} bytes per output pixel",
        busy / n as f64,
        peak_over as f64 / MB,
        peak_over as f64 / mp
    );
}
