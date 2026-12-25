//! Streaming == batch, the two-pass protocol and its errors, and streaming alignment.
mod common;
use common::*;
use focus_stack::{AlignMode, Error, FocusStack, Method, Options, Pass, PixelFormat, PixelFormat16, Rgb, Stacker};

/// Feed frames made on the fly (never all in memory) through a Stacker, both passes.
fn streamed(w: usize, h: usize, n: usize, seed: u32, opts: Options) -> Rgb {
    let (s, d) = scene(w, h, seed);
    let mut st = Stacker::new(w, h, opts).unwrap();
    loop {
        for k in 0..n {
            st.add_frame(&slice(&s, &d, k, n)).unwrap();
        }
        if st.end_pass().unwrap() == Pass::Done {
            break;
        }
    }
    st.finish().unwrap()
}

#[test]
fn streaming_equals_batch() {
    for (w, h, n, seed) in [(320, 240, 6, 11), (199, 101, 3, 12), (100, 80, 1, 13)] {
        let frames = bracket(w, h, n, seed);
        for m in [Method::Pmax, Method::Dmap, Method::Hybrid, Method::Hl] {
            let o = Options { method: m, ..Default::default() };
            assert!(same(&streamed(w, h, n, seed, o), &focus_stack::stack(&frames, m)), "{w}x{h} x{n} {m:?}");
        }
        let o = Options { power: 2.0, levels: 4, ..Default::default() };
        assert!(same(&streamed(w, h, n, seed, o), &focus_stack::stack_pmax(&frames, 4, 2.0)));
    }
}

#[test]
fn pmax_is_one_pass_and_others_ask_for_two() {
    let f = bracket(160, 120, 4, 21);
    for (m, passes) in [(Method::Pmax, 1), (Method::Dmap, 2), (Method::Hybrid, 2), (Method::Hl, 2)] {
        let mut s = Stacker::new(160, 120, Options { method: m, ..Default::default() }).unwrap();
        for x in &f {
            s.add_frame(x).unwrap();
        }
        assert_eq!(s.end_pass().unwrap(), if passes == 1 { Pass::Done } else { Pass::Again }, "{m:?}");
    }
    // Pmax: finish() without end_pass()
    let mut s = Stacker::new(160, 120, Options::default()).unwrap();
    for x in &f {
        s.add_frame(x).unwrap();
    }
    assert!(same(&s.finish().unwrap(), &focus_stack::stack(&f, Method::Pmax)));
}

#[test]
fn errors() {
    let f = bracket(64, 48, 3, 31);
    assert_eq!(Stacker::new(0, 10, Options::default()).err(), Some(Error::EmptySize));
    let mut s = Stacker::new(64, 48, Options::default()).unwrap();
    assert_eq!(s.add_frame(&Rgb::new(63, 48)), Err(Error::FrameSize { expected: (64, 48), got: (63, 48) }));
    assert_eq!(Stacker::new(64, 48, Options::default()).unwrap().finish().err(), Some(Error::NoFrames));
    // second pass: wrong frame, too few frames, finish before the second pass
    let mut s = Stacker::new(64, 48, Options { method: Method::Dmap, ..Default::default() }).unwrap();
    for x in &f {
        s.add_frame(x).unwrap();
    }
    assert_eq!(s.end_pass().unwrap(), Pass::Again);
    assert_eq!(s.add_frame(&f[1]), Err(Error::FrameChanged { index: 0 }));
    s.add_frame(&f[0]).unwrap();
    assert_eq!(s.end_pass(), Err(Error::FrameCount { first_pass: 3, second_pass: 1 }));
    let mut s = Stacker::new(64, 48, Options { method: Method::Hybrid, ..Default::default() }).unwrap();
    for x in &f {
        s.add_frame(x).unwrap();
    }
    assert!(matches!(s.finish(), Err(Error::Order(_))));
}

/// Largest distance (px) between where `got` and `want` send the frame's four corners.
fn corner_err(got: Option<[[f64; 3]; 2]>, want: [[f64; 3]; 2], w: usize, h: usize) -> f64 {
    let g = got.unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    let mut e = 0f64;
    for (x, y) in [(0.0, 0.0), (w as f64, 0.0), (0.0, h as f64), (w as f64, h as f64)] {
        let p = |m: [[f64; 3]; 2]| (m[0][0] * x + m[0][1] * y + m[0][2], m[1][0] * x + m[1][1] * y + m[1][2]);
        let (a, b) = (p(g), p(want));
        e = e.max(((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt());
    }
    e
}

#[test]
fn streaming_alignment_undoes_shift_and_breathing() {
    let (w, h, n) = (480, 360, 6);
    let frames = bracket(w, h, n, 41);
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    // each slice a little bigger and further over than the one before (focus breathing + drift)
    let truth = |k: usize, s: f64, dx: f64, dy: f64| {
        let s = 1.0 + s * k as f64;
        [[s, 0.0, cx * (1.0 - s) + dx * k as f64], [0.0, s, cy * (1.0 - s) + dy * k as f64]]
    };
    let run = |align: AlignMode, align_width: usize, s: f64, dx: f64, dy: f64| {
        let mut st = FocusStack::new(w, h, Options { align, align_width, ..Default::default() }).unwrap();
        for (k, f) in frames.iter().enumerate() {
            st.add_frame(moved(f, 1.0 + s * k as f64, dx * k as f64, dy * k as f64)).unwrap();
        }
        let worst =
            (0..n).map(|k| corner_err(st.aligner().transforms()[k], truth(k, s, dx, dy), w, h)).fold(0.0, f64::max);
        let none = (0..n).map(|k| corner_err(None, truth(k, s, dx, dy), w, h)).fold(0.0, f64::max);
        (worst, none)
    };
    let (ecc, none) = run(AlignMode::Ecc, 1600, 0.004, 1.3, -0.8);
    let (ecc_small, _) = run(AlignMode::Ecc, 240, 0.004, 1.3, -0.8);
    let (shift, none_shift) = run(AlignMode::Shift, 1600, 0.0, 1.5, 1.0);
    let (shift_small, _) = run(AlignMode::Shift, 240, 0.0, 1.5, 1.0);
    println!(
        "worst corner error, px: unaligned {none:.2}, ecc {ecc:.3}, ecc fitted at 240 px {ecc_small:.3}; shift-only bracket: unaligned {none_shift:.2}, shift {shift:.3}, at 240 px {shift_small:.3}"
    );
    assert!(ecc < 0.1 && ecc_small < 0.25 && shift < 0.5 && shift_small < 1.2);
}

#[test]
fn two_pass_with_alignment_replays_the_warps() {
    let (w, h, n) = (240, 180, 4);
    let frames: Vec<Rgb> = bracket(w, h, n, 51)
        .iter()
        .enumerate()
        .map(|(k, f)| moved(f, 1.0 + 0.003 * k as f64, 0.9 * k as f64, 0.0))
        .collect();
    for m in [Method::Dmap, Method::Hybrid, Method::Hl] {
        let mut st = FocusStack::new(w, h, Options { method: m, ..Default::default() }).unwrap();
        loop {
            for f in &frames {
                st.add_frame(f.clone()).unwrap();
            }
            if st.end_pass().unwrap() == Pass::Done {
                break;
            }
        }
        let got = st.finish().unwrap();
        // the same as aligning first (with the same warps) and stacking in batch
        let mut a = focus_stack::Aligner::new(w, h, AlignMode::Ecc, 1600);
        let aligned: Vec<Rgb> = frames.iter().map(|f| a.align(f.clone())).collect();
        assert!(same(&got, &focus_stack::stack(&aligned, m)), "{m:?}");
    }
}

#[test]
fn u8_round_trip_through_a_stack_of_one() {
    let (w, h) = (33, 17);
    let stride = w * 4 + 12;
    let buf: Vec<u8> = (0..stride * h).map(|i| (i * 37 % 256) as u8).collect();
    let mut st = FocusStack::new(w, h, Options::default()).unwrap();
    st.add_u8(&buf, stride, focus_stack::PixelFormat::Bgra8, true).unwrap();
    let out = st.finish().unwrap();
    let mut back = vec![0u8; stride * h];
    out.to_u8(&mut back, stride, focus_stack::PixelFormat::Bgra8, true);
    for y in 0..h {
        for x in 0..w {
            for c in 0..3 {
                assert_eq!(buf[y * stride + 4 * x + c], back[y * stride + 4 * x + c]);
            }
        }
    }
    assert_eq!(
        FocusStack::new(w, h, Options::default()).unwrap().add_u8(
            &buf[..100],
            stride,
            focus_stack::PixelFormat::Bgra8,
            true
        ),
        Err(Error::Buffer)
    );
}

#[test]
fn push_equals_add_frame() {
    let f = bracket(150, 110, 4, 61);
    for m in [Method::Pmax, Method::Dmap, Method::Hybrid, Method::Hl] {
        let mut s = Stacker::new(150, 110, Options { method: m, ..Default::default() }).unwrap();
        let mut pass = 0;
        loop {
            for x in &f {
                if pass == 0 { s.push(x.clone()).unwrap() } else { s.add_frame(x).unwrap() }
            }
            pass += 1;
            if s.end_pass().unwrap() == Pass::Done {
                break;
            }
        }
        assert!(same(&s.finish().unwrap(), &focus_stack::stack(&f, m)), "{m:?}");
    }
    let mut s = Stacker::new(150, 110, Options::default()).unwrap();
    s.push(f[2].clone()).unwrap();
    assert!(same(&s.finish().unwrap(), &f[2]));
}

/// Stack frames given to `add` (both passes, aligned), for each method.
fn stack_with(w: usize, h: usize, m: Method, n: usize, mut add: impl FnMut(&mut FocusStack, usize)) -> Rgb {
    let mut st = FocusStack::new(w, h, Options { method: m, ..Default::default() }).unwrap();
    loop {
        for k in 0..n {
            add(&mut st, k);
        }
        if st.end_pass().unwrap() == Pass::Done {
            break;
        }
    }
    st.finish().unwrap()
}

/// Largest difference between two images as 8-bit sRGB levels.
fn max_u8_diff(a: &Rgb, b: &Rgb) -> i32 {
    let (mut x, mut y) = (vec![0u8; a.w * a.h * 3], vec![0u8; b.w * b.h * 3]);
    a.to_u8(&mut x, a.w * 3, PixelFormat::Rgb8, true);
    b.to_u8(&mut y, b.w * 3, PixelFormat::Rgb8, true);
    x.iter().zip(&y).map(|(p, q)| (*p as i32 - *q as i32).abs()).max().unwrap()
}

/// A drifting, breathing bracket.
fn drifting(w: usize, h: usize, n: usize, seed: u32) -> Vec<Rgb> {
    bracket(w, h, n, seed)
        .iter()
        .enumerate()
        .map(|(k, f)| moved(f, 1.0 + 0.002 * k as f64, 0.7 * k as f64, 0.0))
        .collect()
}

#[test]
fn u16_stacks_like_add_frame() {
    let (w, h, n) = (240, 180, 4);
    let stride = w * 4 + 6; // samples, padded
    let frames = drifting(w, h, n, 71);
    let deep: Vec<Vec<u16>> = frames
        .iter()
        .map(|f| {
            let mut b = vec![0u16; stride * h];
            f.to_u16(&mut b, stride, PixelFormat16::Rgba16, true);
            b
        })
        .collect();
    for m in [Method::Pmax, Method::Dmap, Method::Hybrid, Method::Hl] {
        let got = stack_with(w, h, m, n, |st, k| st.add_u16(&deep[k], stride, PixelFormat16::Rgba16, true).unwrap());
        // exactly add_frame of the decoded frames
        let want = stack_with(w, h, m, n, |st, k| {
            st.add_frame(Rgb::from_u16(&deep[k], w, h, stride, PixelFormat16::Rgba16, true)).unwrap()
        });
        assert!(same(&got, &want), "{m:?}");
        // and, within rounding, the float frames they were made from
        let float = stack_with(w, h, m, n, |st, k| st.add_frame(frames[k].clone()).unwrap());
        let d = max_u8_diff(&got, &float);
        assert!(d <= 1, "{m:?}: {d} levels from the float frames");
    }
}

#[test]
fn u8_and_the_same_frames_widened_to_u16_agree() {
    let (w, h, n) = (240, 180, 4);
    let frames = drifting(w, h, n, 81);
    let narrow: Vec<Vec<u8>> = frames
        .iter()
        .map(|f| {
            let mut b = vec![0u8; w * h * 4];
            f.to_u8(&mut b, w * 4, PixelFormat::Rgba8, true);
            b
        })
        .collect();
    let wide: Vec<Vec<u16>> = narrow.iter().map(|b| b.iter().map(|&v| v as u16 * 257).collect()).collect();
    for m in [Method::Pmax, Method::Dmap, Method::Hybrid, Method::Hl] {
        let a = stack_with(w, h, m, n, |st, k| st.add_u8(&narrow[k], w * 4, PixelFormat::Rgba8, true).unwrap());
        let b = stack_with(w, h, m, n, |st, k| st.add_u16(&wide[k], w * 4, PixelFormat16::Rgba16, true).unwrap());
        let d = max_u8_diff(&a, &b);
        assert!(d <= 1, "{m:?}: {d} levels apart");
    }
}

#[test]
fn u16_round_trip_through_a_stack_of_one() {
    let (w, h) = (33, 17);
    let stride = w * 3 + 5;
    let buf: Vec<u16> = (0..stride * h).map(|i| (i * 7919 % 65536) as u16).collect();
    for srgb in [true, false] {
        let mut st = FocusStack::new(w, h, Options::default()).unwrap();
        st.add_u16(&buf, stride, PixelFormat16::Rgb16, srgb).unwrap();
        let out = st.finish().unwrap();
        let mut back = vec![0u16; stride * h];
        out.to_u16(&mut back, stride, PixelFormat16::Rgb16, srgb);
        for y in 0..h {
            for x in 0..w * 3 {
                let (a, b) = (buf[y * stride + x] as i32, back[y * stride + x] as i32);
                assert!((a - b).abs() <= 1, "{srgb} ({x}, {y}): {a} -> {b}");
            }
        }
    }
    let mut st = FocusStack::new(w, h, Options::default()).unwrap();
    assert_eq!(st.add_u16(&buf[..100], stride, PixelFormat16::Rgb16, true), Err(Error::Buffer));
    assert_eq!(st.add_u16(&buf, w * 3 - 1, PixelFormat16::Rgb16, true), Err(Error::Buffer));
}
