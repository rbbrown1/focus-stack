//! A synthetic sample scene for the demo and the README picture: glass marbles on a sheet of graph paper that tilts
//! away from the camera. Everything is computed (no photos): a sharp image and a depth map, then each slice of the
//! bracket blurs every pixel by how far its depth is from that slice's focus plane, with a little focus breathing and
//! drift between slices, as a lens racking through a bracket does.
//!
//! The same file is the demo's "Try the sample" (`Sample` in the WebAssembly API) and the `scene` example of the
//! command (`cargo run --release -p focus-stack-cli --example scene -- DIR`), so both see the same frames.
use focus_stack::{Gray, Rgb, ops};

/// Blur levels (sigma, in pixels at 1000 px height) that each slice mixes between.
const SIGMAS: [f32; 6] = [0.0, 0.8, 1.6, 3.0, 5.0, 8.0];
/// Blur (sigma at 1000 px) per slice of distance from the focus plane.
const BLUR_PER_SLICE: f32 = 2.4;

/// The scene: a sharp image, its depth map and blurred copies of it.
pub struct Scene {
    w: usize,
    h: usize,
    depth: Gray,
    levels: Vec<Rgb>,
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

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

/// Marbles: centre (x, y as fractions of the height), radius, colour (linear RGB).
const MARBLES: [(f32, f32, f32, [f32; 3]); 5] = [
    (0.30, 0.80, 0.150, [0.70, 0.06, 0.05]),
    (0.66, 0.66, 0.120, [0.05, 0.22, 0.65]),
    (0.98, 0.50, 0.100, [0.06, 0.45, 0.12]),
    (1.22, 0.33, 0.080, [0.80, 0.45, 0.05]),
    (0.50, 0.30, 0.075, [0.55, 0.55, 0.58]),
];

impl Scene {
    /// The scene at `w` x `h` pixels.
    pub fn new(w: usize, h: usize) -> Scene {
        let hf = h as f32;
        let px = 1.0 / hf; // one pixel in height units
        let light = {
            let l = [-0.45f32, -0.6, 0.66];
            let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
            [l[0] / n, l[1] / n, l[2] / n]
        };
        let half = {
            let v = [light[0], light[1], light[2] + 1.0];
            let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            [v[0] / n, v[1] / n, v[2] / n]
        };
        let mut sharp = Rgb::new(w, h);
        let mut depth = Gray { w, h, v: vec![0.0; w * h] };
        // the paper: depth 0 (nearest) at the bottom edge, 1 at the top
        let plane = |y: f32| (1.0 - y).clamp(0.0, 1.0);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let (u, v) = ((x as f32 + 0.5) / hf, (y as f32 + 0.5) / hf);
                // graph paper: fine lines every 1/80, bold every 5th, paper fibre noise
                let line = |t: f32, step: f32, width: f32| {
                    let d = ((t / step).fract() - 0.5).abs() * step; // distance from the middle of a cell
                    smooth(0.5 * step - width - px, 0.5 * step - width + px, d)
                };
                let fine = line(u, 1.0 / 80.0, 0.6 * px).max(line(v, 1.0 / 80.0, 0.6 * px));
                let bold = line(u, 1.0 / 16.0, 1.2 * px).max(line(v, 1.0 / 16.0, 1.2 * px));
                let fibre = 0.05 * (hash(x as i64, y as i64, 1) - 0.5) + 0.03 * (hash(x as i64 / 3, y as i64, 2) - 0.5);
                let paper = [0.80 + fibre, 0.78 + fibre, 0.70 + fibre];
                let ink = [0.12, 0.38, 0.52];
                let mut c = [0.0f32; 3];
                for k in 0..3 {
                    let a = (0.45 * fine).max(0.8 * bold);
                    c[k] = paper[k] * (1.0 - a) + ink[k] * paper[k] * a;
                }
                // soft shadows of the marbles, cast down and to the right
                for &(mx, my, r, _) in &MARBLES {
                    let (dx, dy) = ((u - mx - 0.35 * r) / (1.1 * r), (v - my - 0.45 * r) / (0.8 * r));
                    let s = 1.0 - 0.55 * (1.0 - smooth(0.4, 1.2, (dx * dx + dy * dy).sqrt()));
                    for ch in &mut c {
                        *ch *= s;
                    }
                }
                let mut d = plane(v);
                // marbles (they do not overlap)
                for &(mx, my, r, col) in &MARBLES {
                    let (dx, dy) = ((u - mx) / r, (v - my) / r);
                    let rr = dx * dx + dy * dy;
                    let edge = 1.0 - smooth(1.0 - 1.5 * px / r, 1.0 + 1.5 * px / r, rr.sqrt());
                    if edge <= 0.0 {
                        continue;
                    }
                    let nz = (1.0 - rr.min(1.0)).sqrt();
                    let n = [dx.clamp(-1.0, 1.0), dy.clamp(-1.0, 1.0), nz];
                    let diff = (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
                    let spec = (n[0] * half[0] + n[1] * half[1] + n[2] * half[2]).max(0.0).powi(80);
                    // swirls in the glass: fine stripes that follow the surface
                    let swirl = 0.5 + 0.5 * ((dx * 9.0 + dy * 5.0 + 3.0 * (dy * 4.0).sin()) * 6.0).sin();
                    let grain = hash((u * hf * 0.7) as i64, (v * hf * 0.7) as i64, 3) - 0.5;
                    let rim = 0.25 * (1.0 - nz).powi(3);
                    for k in 0..3 {
                        let body = col[k] * (0.18 + 0.9 * diff) * (0.65 + 0.5 * swirl + 0.25 * grain);
                        let m = (body + rim + 1.4 * spec).min(1.0);
                        c[k] = c[k] * (1.0 - edge) + m * edge;
                    }
                    // depth: the contact point's depth, minus the bulge towards the camera
                    let dm = (plane(my + r) - 0.9 * r * nz).clamp(0.0, 1.0);
                    if edge > 0.5 {
                        d = dm;
                    }
                }
                sharp.px[i] = c;
                depth.v[i] = d;
            }
        }
        let scale = hf / 1000.0;
        let levels = SIGMAS
            .iter()
            .map(|&s| {
                if s == 0.0 {
                    return sharp.clone();
                }
                let c: Vec<Gray> = (0..3).map(|c| ops::gaussian(&ops::channel(&sharp, c), s * scale)).collect();
                ops::from_channels(&c[0], &c[1], &c[2])
            })
            .collect();
        Scene { w, h, depth, levels }
    }

    /// Slice `k` (0-based, nearest first) of an `n`-slice bracket, linear RGB.
    pub fn slice(&self, k: usize, n: usize) -> Rgb {
        let (w, h) = (self.w, self.h);
        let span = (n.max(2) - 1) as f32;
        let mut f = Rgb::new(w, h);
        let top = SIGMAS[SIGMAS.len() - 1];
        for i in 0..w * h {
            let s = (BLUR_PER_SLICE * (self.depth.v[i] * span - k as f32).abs()).min(top);
            let j = SIGMAS.iter().rposition(|&x| x <= s).unwrap_or(0).min(SIGMAS.len() - 2);
            let t = ((s - SIGMAS[j]) / (SIGMAS[j + 1] - SIGMAS[j])).clamp(0.0, 1.0);
            let (a, b) = (self.levels[j].px[i], self.levels[j + 1].px[i]);
            f.px[i] = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        }
        // focus breathing (0.1 % per slice) and a little drift
        let (sc, dx, dy) = (1.0 + 0.001 * k as f64, 0.4 * k as f64, -0.25 * k as f64);
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let m = [[sc, 0.0, cx * (1.0 - sc) + dx], [0.0, sc, cy * (1.0 - sc) + dy]];
        ops::warp_affine_inv(&f, ops::invert_affine(m))
    }
}
