//! The library with custom options, on synthetic frames: each method through the streaming API, and the batch
//! helper for frames already in memory.
//!
//!   cargo run --release -p focus-stack --example custom_options
use focus_stack::{AlignMode, FocusStack, Method, Options, Pass, Rgb};

/// A test card that is sharp in one vertical band per frame and flat grey elsewhere.
fn frame(w: usize, h: usize, k: usize, n: usize) -> Rgb {
    let mut f = Rgb::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let in_focus = x * n / w == k;
            let v = if in_focus && (x / 3 + y / 3) % 2 == 0 {
                0.9
            } else if in_focus {
                0.1
            } else {
                0.5
            };
            f.px[y * w + x] = [v, v, v];
        }
    }
    f
}

fn main() -> Result<(), focus_stack::Error> {
    let (w, h, n) = (320, 240, 4);
    let frames: Vec<Rgb> = (0..n).map(|k| frame(w, h, k, n)).collect();

    for method in [Method::Pmax, Method::Dmap, Method::Hybrid, Method::Hl] {
        let opts = Options {
            method,
            power: 2.0,             // harder selection between slices
            levels: 5,              // fewer pyramid levels
            align: AlignMode::None, // the frames are already aligned
            ..Options::default()
        };
        let mut stack = FocusStack::new(w, h, opts)?;
        let mut passes = 1;
        loop {
            for f in &frames {
                stack.add_frame(f.clone())?;
            }
            if stack.end_pass()? == Pass::Done {
                break;
            }
            passes += 1;
        }
        let out = stack.finish()?;
        println!("{method:?}: {passes} pass(es), {}x{}", out.w, out.h);
    }

    // Batch: all frames in memory, default options for the method.
    let out = focus_stack::stack(&frames, Method::Pmax);
    println!("batch Pmax: {}x{}", out.w, out.h);
    Ok(())
}
