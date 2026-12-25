//! Golden tests for stacking and ECC: reference outputs on fixed frames, stored in tests/golden/ (see its README).
#![allow(clippy::needless_range_loop)]
use focus_stack::Rgb;
use std::path::PathBuf;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}
fn u32s(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()) as usize
}

fn floats(name: &str) -> (usize, usize, usize, Vec<f32>) {
    let b = std::fs::read(dir().join(format!("{name}.f32"))).unwrap();
    (
        u32s(&b, 0),
        u32s(&b, 1),
        u32s(&b, 2),
        b[12..].chunks(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect(),
    )
}

fn rgb(name: &str) -> Rgb {
    let (w, h, c, v) = floats(name);
    assert_eq!(c, 3);
    Rgb { w, h, px: v.chunks(3).map(|p| [p[0], p[1], p[2]]).collect() }
}

/// (max abs difference, fraction of pixels off by more than 0.01): pyramid edges differ slightly from OpenCV's.
fn compare(a: &Rgb, b: &Rgb) -> (f32, f64) {
    let d: Vec<f32> =
        a.px.iter().zip(&b.px).map(|(p, q)| (0..3).map(|c| (p[c] - q[c]).abs()).fold(0.0, f32::max)).collect();
    (d.iter().cloned().fold(0.0, f32::max), d.iter().filter(|x| **x > 0.01).count() as f64 / d.len() as f64)
}

#[test]
fn stacking_matches_reference() {
    use focus_stack::{Method, stack};
    let slices: Vec<Rgb> = (0..3).map(|k| rgb(&format!("stack.in{k}"))).collect();
    for (m, name) in [(Method::Pmax, "pmax"), (Method::Dmap, "dmap"), (Method::Hybrid, "hybrid")] {
        let (mx, off) = compare(&stack(&slices, m), &rgb(&format!("stack.{name}")));
        println!("{name}: max diff {mx:.4}, {:.2} % of pixels off by > 0.01", off * 100.0);
        assert!(off < 0.02, "{name}: {:.2} % of pixels differ", off * 100.0);
    }
}

#[test]
fn ecc_matches_opencv() {
    let (r, m) = (rgb("ecc.ref"), rgb("ecc.moved"));
    let a = focus_stack::ops::gaussian(&focus_stack::luma(&r), 2.0);
    let b = focus_stack::ops::gaussian(&focus_stack::luma(&m), 2.0);
    let got = focus_stack::ecc_affine(&a, &b, 100, 1e-6).unwrap();
    let want: Vec<Vec<f64>> = serde_json::from_str(&std::fs::read_to_string(dir().join("ecc.json")).unwrap()).unwrap();
    println!("ecc rust {got:?}\nopencv {want:?}");
    // same or better: compare both with the true map the fixture was made with
    let truth = [[1.016, 0.002, -2.3], [-0.001, 1.016, 1.7]];
    let err = |m: &dyn Fn(usize, usize) -> f64| {
        let mut e = 0.0f64;
        for i in 0..2 {
            for j in 0..3 {
                e = e.max((m(i, j) - truth[i][j]).abs() * if j == 2 { 0.01 } else { 1.0 });
            }
        }
        e
    };
    let (er, eo) = (err(&|i, j| got[i][j]), err(&|i, j| want[i][j]));
    println!("max error vs truth: rust {er:.2e}, opencv {eo:.2e}");
    assert!(er <= eo * 1.5 + 2e-4, "rust {er} vs opencv {eo}");
}
