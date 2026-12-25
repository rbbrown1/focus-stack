//! Synthetic focus brackets: a textured scene with a depth map (a tilted plane and a dome), each slice sharp where its
//! focus plane meets the scene and blurred elsewhere, plus a few small specular highlights.
#![allow(dead_code)]
use focus_stack::{Gray, Rgb, ops};

pub fn scene(w: usize, h: usize, seed: u32) -> (Rgb, Gray) {
    let mut s = seed.wrapping_mul(2654435761) | 1;
    let mut rnd = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32) / (u32::MAX as f32)
    };
    let noise: Vec<f32> = (0..w * h).map(|_| rnd()).collect();
    let mut img = Rgb::new(w, h);
    let mut depth = Gray { w, h, v: vec![0.0; w * h] };
    let (cx, cy, r) = (w as f32 * 0.6, h as f32 * 0.45, w.min(h) as f32 * 0.3);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let (fx, fy) = (x as f32, y as f32);
            // fine texture + noise (only sharp where in focus) on coarse shapes that survive the blur
            let blocks = if ((x / 40) + (y / 40)) % 2 == 0 { 0.1 } else { -0.1 };
            let t = (0.45
                + 0.15 * (fx / 3.1).sin() * (fy / 4.7).cos()
                + 0.15 * noise[i]
                + 0.2 * (fx / 23.0 + fy / 57.0).sin() * (fy / 31.0).cos()
                + blocks)
                .clamp(0.0, 1.0);
            img.px[i] = [t * 0.8, t * 0.6 + 0.1, 0.3 + 0.4 * (1.0 - t)];
            let d2 = (fx - cx).powi(2) + (fy - cy).powi(2);
            depth.v[i] = if d2 < r * r { 1.0 - (d2 / (r * r)).sqrt() } else { fx / w as f32 * 0.6 };
            // highlights: a few small bright dots on the dome
            if (x % 37 == 5 && y % 29 == 7) && d2 < r * r {
                img.px[i] = [1.0, 1.0, 1.0];
            }
        }
    }
    (img, depth)
}

/// Slice k of n: the scene blurred by |depth·(n−1) − k| (two blur levels mixed per pixel).
pub fn slice(sharp: &Rgb, depth: &Gray, k: usize, n: usize) -> Rgb {
    let (w, h) = (sharp.w, sharp.h);
    let blur = |s: f32| -> Rgb {
        let c: Vec<Gray> = (0..3).map(|c| ops::gaussian(&ops::channel(sharp, c), s)).collect();
        ops::from_channels(&c[0], &c[1], &c[2])
    };
    let (b1, b2) = (blur(1.0), blur(2.5));
    let mut out = Rgb::new(w, h);
    for i in 0..w * h {
        let d = (depth.v[i] * (n.max(2) - 1) as f32 - k as f32).abs();
        for c in 0..3 {
            out.px[i][c] = if d < 1.0 {
                sharp.px[i][c] * (1.0 - d) + b1.px[i][c] * d
            } else {
                let t = (d - 1.0).min(1.0);
                b1.px[i][c] * (1.0 - t) + b2.px[i][c] * t
            };
        }
    }
    out
}

pub fn bracket(w: usize, h: usize, n: usize, seed: u32) -> Vec<Rgb> {
    let (s, d) = scene(w, h, seed);
    (0..n).map(|k| slice(&s, &d, k, n)).collect()
}

/// Shift (dx, dy) and scale k about the centre: what a moving lens does to a slice.
pub fn moved(f: &Rgb, k: f64, dx: f64, dy: f64) -> Rgb {
    let (cx, cy) = (f.w as f64 / 2.0, f.h as f64 / 2.0);
    let m = [[k, 0.0, cx * (1.0 - k) + dx], [0.0, k, cy * (1.0 - k) + dy]];
    ops::warp_affine_inv(f, ops::invert_affine(m))
}

pub fn bits(a: &Rgb) -> Vec<u32> {
    a.px.iter().flatten().map(|v| v.to_bits()).collect()
}
pub fn same(a: &Rgb, b: &Rgb) -> bool {
    (a.w, a.h) == (b.w, b.h) && bits(a) == bits(b)
}
