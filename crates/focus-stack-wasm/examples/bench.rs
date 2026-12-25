//! Native side of the WebAssembly speed test (docs/wasm.md): the same synthetic bracket and the same calls as the
//! browser run (scripts/wasm-bench.mjs), so the times compare. Frame generation is not timed.
//!   cargo run --release --example bench -- 4000 3000 8 pmax [ecc]
//! RAYON_NUM_THREADS=1 for one thread. Prints JSON: ms, peak RSS (VmHWM).
use focus_stack::{FocusStack, Options, Pass, PixelFormat};
use focus_stack_wasm::{parse_align, parse_method, synth};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: usize| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (w, h, n) = (num(0, 4000), num(1, 3000), num(2, 8));
    let method = a.get(3).map_or("pmax", |s| s.as_str());
    let opts = Options {
        method: parse_method(method).unwrap(),
        align: parse_align(a.get(4).map_or("ecc", |s| s.as_str())).unwrap(),
        ..Default::default()
    };
    let mut st = FocusStack::new(w, h, opts).unwrap();
    let mut busy = 0.0;
    loop {
        for k in 0..n {
            let f = synth::frame(w, h, k, n);
            let t = Instant::now();
            st.add_u8(&f, w * 4, PixelFormat::Rgba8, true).unwrap();
            busy += t.elapsed().as_secs_f64();
        }
        let t = Instant::now();
        let again = st.end_pass().unwrap() == Pass::Again;
        busy += t.elapsed().as_secs_f64();
        if !again {
            break;
        }
    }
    let t = Instant::now();
    let img = st.finish().unwrap();
    let mut out = vec![0u8; w * h * 4];
    img.to_u8(&mut out, w * 4, PixelFormat::Rgba8, true);
    busy += t.elapsed().as_secs_f64();
    let hwm = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM"))
                .map(|l| l.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.0)
        })
        .unwrap_or(0.0);
    println!(
        "{{\"w\":{w},\"h\":{h},\"n\":{n},\"method\":\"{method}\",\"threads\":{},\"ms\":{:.0},\"peak_mb\":{hwm:.0}}}",
        rayon::current_num_threads(),
        busy * 1000.0
    );
}
