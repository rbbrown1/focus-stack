//! A synthetic focus bracket for tests and speed runs: a sharp textured scene on a sloped, bumped depth surface;
//! slice `k` of `n` is sharp where the depth is near `k / (n - 1)` and loses its fine detail away from it, with a
//! little focus breathing (each slice 0.04 % larger than the one before) so the aligner has work to do.
use rayon::prelude::*;

#[inline]
fn hash(x: i64, y: i64, c: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ c.wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Slice `k` (0-based) of an `n`-slice bracket, `w` x `h`, as 8-bit sRGB RGBA.
pub fn frame(w: usize, h: usize, k: usize, n: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    let s = 1.0 + 0.0004 * k as f32;
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let span = (n.max(2) - 1) as f32;
    let unit = w.max(h) as f32;
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            // scene coordinates (breathing: the slice is scaled about the centre)
            let (u, v) = ((x as f32 - cx) / s + cx, (y as f32 - cy) / s + cy);
            let (nu, nv) = (u / unit, v / unit);
            // depth: a slope with a round bump in the middle, 0..1
            let r2 = (nu - 0.5 * w as f32 / unit).powi(2) + (nv - 0.5 * h as f32 / unit).powi(2);
            let d = (0.65 * nu + 0.2 * nv + 0.5 * (-r2 * 18.0).exp()).clamp(0.0, 1.0);
            let b = ((d * span - k as f32).abs() / 1.2).min(1.0);
            let keep = 1.0 - b;
            let (iu, iv) = (u.floor() as i64, v.floor() as i64);
            let cell = ((iu >> 3) + (iv >> 3)) & 1;
            for c in 0..3 {
                let low = 0.35 + 0.15 * (nu * 7.0 + c as f32).sin() * (nv * 5.0 - c as f32).cos() + 0.1 * d;
                let fine = 0.22 * (hash(iu, iv, c as u64) - 0.5)
                    + 0.12 * (cell as f32 - 0.5)
                    + 0.08 * ((u * 0.9).sin() * (v * 1.3).sin());
                let val = (low + keep * fine).clamp(0.0, 1.0);
                row[x * 4 + c] = (val * 255.0 + 0.5) as u8;
            }
            row[x * 4 + 3] = 255;
        }
    });
    out
}
