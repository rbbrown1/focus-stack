//! Output fingerprints: alignment and every method through the streaming API (8-bit sRGB BGRA in and out, as the C ABI
//! is used), and the batch functions. Outputs are held bit for bit to the fingerprints below. They depend on the
//! platform's libm (exp, powf), so they are checked on x86_64 Linux, where they were recorded; elsewhere the tests only
//! check that runs are deterministic. A change that alters output on purpose re-records them: run with
//! FS_GOLDEN_PRINT=1 and paste the printed tables.
mod common;
use common::*;
use focus_stack::{AlignMode, FocusStack, Method, Options, Pass, PixelFormat, Rgb};

fn fnv(v: impl Iterator<Item = u32>) -> u64 {
    v.fold(0xcbf2_9ce4_8422_2325, |h, x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
}

/// A drifting, breathing bracket as 8-bit sRGB BGRA, stacked: (fingerprint of the f32 output, of the 8-bit output).
fn run(w: usize, h: usize, n: usize, seed: u32, opts: Options) -> (u64, u64) {
    let frames: Vec<Vec<u8>> = bracket(w, h, n, seed)
        .iter()
        .enumerate()
        .map(|(k, f)| {
            let f = moved(f, 1.0 + 0.0015 * k as f64, 0.7 * k as f64, -0.45 * k as f64);
            let mut b = vec![0u8; w * 4 * h];
            f.to_u8(&mut b, w * 4, PixelFormat::Bgra8, true);
            b
        })
        .collect();
    let mut st = FocusStack::new(w, h, opts).unwrap();
    loop {
        for b in &frames {
            st.add_u8(b, w * 4, PixelFormat::Bgra8, true).unwrap();
        }
        if st.end_pass().unwrap() == Pass::Done {
            break;
        }
    }
    let out: Rgb = st.finish().unwrap();
    let mut b = vec![0u8; w * 4 * h];
    out.to_u8(&mut b, w * 4, PixelFormat::Bgra8, true);
    (fnv(out.px.iter().flatten().map(|v| v.to_bits())), fnv(b.iter().map(|x| *x as u32)))
}

fn cases() -> Vec<(&'static str, usize, usize, usize, u32, Options)> {
    let o = Options::default();
    vec![
        ("pmax ecc", 384, 256, 5, 1, o),
        ("pmax ecc fitted small", 384, 256, 5, 2, Options { align_width: 150, ..o }),
        ("pmax shift", 301, 203, 4, 3, Options { align: AlignMode::Shift, ..o }),
        (
            "pmax none, levels 4, power 2",
            257,
            191,
            3,
            4,
            Options { align: AlignMode::None, levels: 4, power: 2.0, ..o },
        ),
        ("dmap ecc", 384, 256, 5, 5, Options { method: Method::Dmap, ..o }),
        ("hybrid ecc", 384, 256, 5, 6, Options { method: Method::Hybrid, ..o }),
        ("hl ecc", 384, 256, 6, 7, Options { method: Method::Hl, ..o }),
        (
            "hl shift, rim 2",
            320,
            240,
            4,
            8,
            Options { method: Method::Hl, align: AlignMode::Shift, hl_rim: 2, hl_threshold: 0.5, ..o },
        ),
    ]
}

const GOLDEN: [(&str, u64, u64); 8] = [
    ("pmax ecc", 0x42c2dad4f4ae3c6e, 0xbc0e657a73770748),
    ("pmax ecc fitted small", 0x3d248f424eefa7b5, 0xe526bdfa30227276),
    ("pmax shift", 0x68ab46e3a7c49f15, 0x0c64e287ff940a2f),
    ("pmax none, levels 4, power 2", 0x22446b6d6a5776cc, 0x569e2d61bf7a4045),
    ("dmap ecc", 0x2a53ad5edf251286, 0x34dc4c7342969459),
    ("hybrid ecc", 0x875a2982eee22a81, 0x4c246699b828c59a),
    ("hl ecc", 0xd12ac034c6cc1275, 0x04ace57c081f3386),
    ("hl shift, rim 2", 0xfd9801a9a422c3a0, 0xbbf5214ad808f0a4),
];

#[test]
fn pipeline_matches_golden() {
    let got: Vec<(&str, u64, u64)> = cases()
        .into_iter()
        .map(|(name, w, h, n, seed, o)| {
            let (a, b) = run(w, h, n, seed, o);
            assert_eq!(run(w, h, n, seed, o), (a, b), "{name}: not deterministic");
            (name, a, b)
        })
        .collect();
    if std::env::var_os("FS_GOLDEN_PRINT").is_some() {
        for (name, a, b) in &got {
            println!("    (\"{name}\", 0x{a:016x}, 0x{b:016x}),");
        }
    }
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        for ((name, a, b), (gname, ga, gb)) in got.iter().zip(GOLDEN.iter()) {
            assert_eq!(name, gname);
            assert_eq!((*a, *b), (*ga, *gb), "{name}: output changed (f32 0x{a:016x}, 8-bit 0x{b:016x})");
        }
        assert_eq!(got.len(), GOLDEN.len(), "golden table out of date");
    }
}

/// The batch functions and the public measures, on synthetic brackets: (name, fingerprint).
fn batch() -> Vec<(&'static str, u64)> {
    let img = |a: &Rgb| fnv(a.px.iter().flatten().map(|v| v.to_bits()));
    let gray = |g: &focus_stack::Gray| fnv(g.v.iter().map(|v| v.to_bits()));
    let imgs = |v: &[Rgb]| fnv(v.iter().map(|a| img(a) as u32 ^ (img(a) >> 32) as u32));
    let map = |m: Option<[[f64; 3]; 2]>| {
        fnv(m.unwrap().iter().flatten().flat_map(|v| [v.to_bits() as u32, (v.to_bits() >> 32) as u32]))
    };
    let f = bracket(257, 193, 5, 2);
    let moved: Vec<Rgb> =
        f.iter().enumerate().map(|(k, s)| moved(s, 1.0 + 0.002 * k as f64, 0.7 * k as f64, -0.4 * k as f64)).collect();
    let steps: Vec<f64> = (0..5).map(|k| 100.0 * k as f64).collect();
    let (dm, z, conf) = focus_stack::stack_dmap(&f);
    let l: Vec<_> = f.iter().map(focus_stack::luma).collect();
    let (tw, th, tz, tok) = focus_stack::depth_tiles(&l, 12);
    let (a, b) =
        (focus_stack::ops::gaussian(&l[0], 2.0), focus_stack::ops::gaussian(&focus_stack::luma(&moved[4]), 2.0));
    let mask: Vec<u8> = (0..a.v.len()).map(|i| (i % 7 != 0) as u8).collect();
    vec![
        ("stack pmax", img(&focus_stack::stack(&f, Method::Pmax))),
        ("stack dmap", img(&focus_stack::stack(&f, Method::Dmap))),
        ("stack hybrid", img(&focus_stack::stack(&f, Method::Hybrid))),
        ("stack hl", img(&focus_stack::stack(&f, Method::Hl))),
        ("stack_pmax 3 1.0", img(&focus_stack::stack_pmax(&f, 3, 1.0))),
        ("stack_pmax 8 2.5", img(&focus_stack::stack_pmax(&f, 8, 2.5))),
        ("stack_hl 0.5 2", img(&focus_stack::stack_hl(&f, 6, 1.5, 0.5, 2))),
        ("stack_dmap", img(&dm) ^ gray(&z).rotate_left(1) ^ gray(&conf).rotate_left(2)),
        ("align", imgs(&focus_stack::align(&moved, &steps, 1e-5, (128.0, 96.0)))),
        ("align_shift", imgs(&focus_stack::align_shift(&moved))),
        ("ecc_align", imgs(&focus_stack::ecc_align(&moved, 2.0, 200))),
        ("ecc_affine", map(focus_stack::ecc_affine(&a, &b, 100, 1e-6))),
        ("ecc_affine_masked", map(focus_stack::ecc_affine_masked(&a, &b, Some(&mask), 100, 1e-6))),
        ("sharpness", gray(&focus_stack::sharpness(&l[0], 1.2))),
        (
            "depth_tiles",
            fnv([tw as u32, th as u32]
                .into_iter()
                .chain(tz.iter().map(|v| v.to_bits()))
                .chain(tok.iter().map(|b| *b as u32))),
        ),
    ]
}

const BATCH: [(&str, u64); 15] = [
    ("stack pmax", 0x594b7ff9d858fc6b),
    ("stack dmap", 0x1d33a981cd681578),
    ("stack hybrid", 0x74470a1ad94f97cb),
    ("stack hl", 0x208e91f0942d0d80),
    ("stack_pmax 3 1.0", 0x5622cf674316561e),
    ("stack_pmax 8 2.5", 0x64347c47336ba2a3),
    ("stack_hl 0.5 2", 0x6bdfe6ef545650d2),
    ("stack_dmap", 0x628239bd5c9f4fa1),
    ("align", 0xec35e97ede47b581),
    ("align_shift", 0xb2895feaaddfb69d),
    ("ecc_align", 0x0ae0c07304996b6e),
    ("ecc_affine", 0x3e26691a42cf3aa8),
    ("ecc_affine_masked", 0xef90cc1469cd03c4),
    ("sharpness", 0x1c90862a37f0f759),
    ("depth_tiles", 0xac12b0cdd0d9a1af),
];

#[test]
fn batch_functions_match_golden() {
    let got = batch();
    assert_eq!(batch(), got, "not deterministic");
    if std::env::var_os("FS_GOLDEN_PRINT").is_some() {
        for (name, a) in &got {
            println!("    (\"{name}\", 0x{a:016x}),");
        }
    }
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        assert_eq!(got, BATCH, "output changed");
    }
}
