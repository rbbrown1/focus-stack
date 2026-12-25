//! Slice alignment. Batch: undo focus breathing (scale about the optical axis), then a
//! phase-correlation shift against the middle slice, or the affine ECC chain from the middle slice outwards.
//! Streaming ([`Aligner`]): each frame is fitted on a downscaled copy as it arrives and warped at full size.
use crate::{Gray, Rgb, luma, ops};
use rayon::prelude::*;

/// Undo focus breathing (rescale each slice about the optical axis by exp(rate·(mean step − step))), then remove small
/// sideways shifts by phase correlation against the middle slice. `centre`: the optical axis in frame pixels.
pub fn align(frames: &[Rgb], steps: &[f64], rate: f64, centre: (f64, f64)) -> Vec<Rgb> {
    align_with(frames, steps, rate, centre, false)
}

/// [`align`], with the ECC chain ([`ecc_align`]) instead of the shift-only correction after the breathing scale when
/// `ecc` is set.
pub fn align_with(frames: &[Rgb], steps: &[f64], rate: f64, centre: (f64, f64), ecc: bool) -> Vec<Rgb> {
    let r = steps.iter().sum::<f64>() / steps.len() as f64;
    let scaled: Vec<Rgb> = frames
        .par_iter()
        .zip(steps)
        .map(|(f, s)| {
            let k = (rate * (r - s)).exp();
            if (k - 1.0).abs() < 1e-7 {
                return f.clone();
            }
            let m = [[k, 0.0, centre.0 * (1.0 - k)], [0.0, k, centre.1 * (1.0 - k)]];
            ops::warp_affine_inv(f, ops::invert_affine(m))
        })
        .collect();
    if ecc { ecc_align(&scaled, 2.0, 1600) } else { align_shift(&scaled) }
}

/// Remove small shifts by phase correlation against the middle slice. A shift of more than 3 % of the frame, or a weak
/// correlation peak, is ignored.
pub fn align_shift(frames: &[Rgb]) -> Vec<Rgb> {
    if frames.len() < 2 {
        return frames.to_vec();
    }
    let r = frames.len() / 2;
    let g: Vec<Gray> = frames.par_iter().map(|f| ops::gaussian(&luma(f), 1.0)).collect();
    let pr = ops::PhaseRef::new(&g[r]);
    frames
        .par_iter()
        .enumerate()
        .map(|(i, f)| {
            if i == r {
                return f.clone();
            }
            let (dx, dy, resp) = pr.correlate(&g[i]);
            if resp < 0.05 || dx.abs() > 0.03 * f.w as f64 || dy.abs() > 0.03 * f.h as f64 {
                return f.clone();
            }
            ops::warp_affine_inv(f, [[1.0, 0.0, dx], [0.0, 1.0, dy]])
        })
        .collect()
}

/// Affine ECC (Evangelidis & Psarakis 2008, as cv2.findTransformECC with MOTION_AFFINE): the 2x3 map M such that
/// image(M · x) best matches template(x). Returns None when it does not converge.
pub fn ecc_affine(template: &Gray, image: &Gray, iters: usize, eps: f64) -> Option<[[f64; 3]; 2]> {
    ecc_affine_masked(template, image, None, iters, eps)
}

/// ecc_affine counting only template pixels where `mask` is non-zero (cv2.findTransformECC's inputMask).
pub fn ecc_affine_masked(
    template: &Gray,
    image: &Gray,
    mask: Option<&[u8]>,
    iters: usize,
    eps: f64,
) -> Option<[[f64; 3]; 2]> {
    ecc_affine_from(template, image, mask, IDENTITY, iters, eps)
}

/// ecc_affine_masked starting from the map `init` instead of the identity (a guess from the previous slice).
pub fn ecc_affine_from(
    template: &Gray,
    image: &Gray,
    mask: Option<&[u8]>,
    init: [[f64; 3]; 2],
    iters: usize,
    eps: f64,
) -> Option<[[f64; 3]; 2]> {
    use nalgebra::{Matrix6, Vector6};
    let (w, h) = (template.w, template.h);
    let mut m = init;
    let (gx, gy) = ops::sobel(image);
    let sample = |g: &Gray, x: f64, y: f64| -> Option<f64> {
        if x < 0.0 || y < 0.0 || x > (g.w - 1) as f64 || y > (g.h - 1) as f64 {
            return None;
        }
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(g.w - 1), (y0 + 1).min(g.h - 1));
        let (tx, ty) = (x - x0 as f64, y - y0 as f64);
        Some(
            (g.v[y0 * g.w + x0] as f64 * (1.0 - tx) + g.v[y0 * g.w + x1] as f64 * tx) * (1.0 - ty)
                + (g.v[y1 * g.w + x0] as f64 * (1.0 - tx) + g.v[y1 * g.w + x1] as f64 * tx) * ty,
        )
    };
    // One parallel pass per iteration collects every sum the update needs (means are folded in algebraically afterwards):
    // n, Σt, Σi, Σt², Σi², Σti, Σg, Σg·gᵀ, Σg·i, Σg·t, with g the warp Jacobian times the image gradient.
    #[derive(Clone, Copy)]
    struct Acc {
        n: f64,
        st: f64,
        si: f64,
        stt: f64,
        sii: f64,
        sti: f64,
        sg: Vector6<f64>,
        hm: Matrix6<f64>,
        gi: Vector6<f64>,
        gt: Vector6<f64>,
    }
    impl Acc {
        fn zero() -> Self {
            Acc {
                n: 0.0,
                st: 0.0,
                si: 0.0,
                stt: 0.0,
                sii: 0.0,
                sti: 0.0,
                sg: Vector6::zeros(),
                hm: Matrix6::zeros(),
                gi: Vector6::zeros(),
                gt: Vector6::zeros(),
            }
        }
        fn add(mut self, o: Acc) -> Acc {
            self.n += o.n;
            self.st += o.st;
            self.si += o.si;
            self.stt += o.stt;
            self.sii += o.sii;
            self.sti += o.sti;
            self.sg += o.sg;
            self.hm += o.hm;
            self.gi += o.gi;
            self.gt += o.gt;
            self
        }
    }
    let mut last_rho = -1.0;
    for _ in 0..iters {
        // warp the image (and its gradients, scaled by 1/8 for Sobel) with the current map, over pixels that land inside
        let a = (0..h)
            .into_par_iter()
            .map(|y| {
                let mut a = Acc::zero();
                for x in 0..w {
                    if mask.is_some_and(|mk| mk[y * w + x] == 0) {
                        continue;
                    }
                    let (sx, sy) = (
                        m[0][0] * x as f64 + m[0][1] * y as f64 + m[0][2],
                        m[1][0] * x as f64 + m[1][1] * y as f64 + m[1][2],
                    );
                    if let (Some(v), Some(dx), Some(dy)) =
                        (sample(image, sx, sy), sample(&gx, sx, sy), sample(&gy, sx, sy))
                    {
                        let (dx, dy, t) = (dx / 8.0, dy / 8.0, template.v[y * w + x] as f64);
                        let (xf, yf) = (x as f64, y as f64);
                        let g = Vector6::new(dx * xf, dx * yf, dx, dy * xf, dy * yf, dy);
                        a.n += 1.0;
                        a.st += t;
                        a.si += v;
                        a.stt += t * t;
                        a.sii += v * v;
                        a.sti += t * v;
                        a.sg += g;
                        a.hm += g * g.transpose();
                        a.gi += g * v;
                        a.gt += g * t;
                    }
                }
                a
            })
            .collect::<Vec<Acc>>()
            .into_iter()
            .fold(Acc::zero(), Acc::add); // rows summed in order: the same map on every run and core count
        if a.n < 100.0 {
            return None;
        }
        let (tm, im) = (a.st / a.n, a.si / a.n);
        let pi = a.gi - a.sg * im; // Σ g·(i − ī)
        let pt = a.gt - a.sg * tm; // Σ g·(t − t̄)
        let hinv = a.hm.try_inverse()?;
        let tn = (a.stt - a.n * tm * tm).max(0.0).sqrt();
        let inorm2 = (a.sii - a.n * im * im).max(0.0);
        let corr = a.sti - a.n * tm * im;
        let rho = corr / (tn * inorm2.sqrt()).max(1e-30);
        let num = inorm2 - (pi.transpose() * hinv * pi)[0];
        let den = corr - (pt.transpose() * hinv * pi)[0];
        if den <= 0.0 {
            return None;
        }
        let lambda = num / den;
        let ge = pt * lambda - pi; // Σ g·(λ(t − t̄) − (i − ī))
        let dp = hinv * ge;
        m[0][0] += dp[0];
        m[0][1] += dp[1];
        m[0][2] += dp[2];
        m[1][0] += dp[3];
        m[1][1] += dp[4];
        m[1][2] += dp[5];
        if (rho - last_rho).abs() < eps {
            break;
        }
        last_rho = rho;
    }
    Some(m)
}

/// Scale-aware slice alignment for stacks whose magnification changes slice to slice: an
/// ECC affine fit from the middle slice outwards, each slice to its already-aligned neighbour, fitted on a copy at most
/// max_w px wide and applied at full size.
pub fn ecc_align(frames: &[Rgb], blur: f32, max_w: usize) -> Vec<Rgb> {
    let n = frames.len();
    if n < 2 {
        return frames.to_vec();
    }
    let k = (max_w as f64 / frames[0].w as f64).min(1.0);
    let small = |f: &Rgb| {
        let g = luma(f);
        let g = if k < 1.0 {
            let r = ops::resize(
                &Rgb { w: g.w, h: g.h, px: g.v.iter().map(|v| [*v; 3]).collect() },
                (g.w as f64 * k) as usize,
                (g.h as f64 * k) as usize,
            );
            Gray { w: r.w, h: r.h, v: r.px.iter().map(|p| p[0]).collect() }
        } else {
            g
        };
        ops::gaussian(&g, blur)
    };
    let mid = n / 2;
    let mut out: Vec<Option<Rgb>> = vec![None; n];
    out[mid] = Some(frames[mid].clone());
    let small_mid = small(&frames[mid]);
    for range in [(mid + 1..n).collect::<Vec<_>>(), (0..mid).rev().collect()] {
        let mut a = small_mid.clone();
        for i in range {
            let b = small(&frames[i]);
            let mut m = ecc_affine(&a, &b, 100, 1e-6).unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
            m[0][2] /= k;
            m[1][2] /= k;
            let f = ops::warp_affine_inv(&frames[i], m);
            a = small(&f);
            out[i] = Some(f);
        }
    }
    out.into_iter().map(|f| f.unwrap()).collect()
}

// ------------------------------------------------------------------------------------------------ streaming

/// How [`Aligner`] lines frames up: not at all, a shift found by phase correlation against the first frame, or an
/// affine ECC fit (scale, shift, small rotation: focus breathing included) of each frame to the previous aligned one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignMode {
    /// Frames are used as they come.
    None,
    /// Translation by phase correlation.
    Shift,
    /// Affine ECC fit: scale (focus breathing), shift, small rotation. The default.
    Ecc,
}

const IDENTITY: [[f64; 3]; 2] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

/// Streaming slice alignment: frames arrive one at a time in focus order and leave aligned to the first one. Each is
/// fitted on a luma copy at most `max_w` px wide against the previous frame as aligned (the only thing kept between
/// frames), starting from the previous frame's map, and warped once at full size. A fit that fails or moves the frame
/// implausibly far keeps the previous frame's map. [`rewind`](Aligner::rewind) replays the same warps for a second
/// pass over the same frames.
pub struct Aligner {
    mode: AlignMode,
    k: f64,
    sw: usize,
    sh: usize,
    w: usize,
    h: usize,
    prev: Option<Gray>,
    maps: Vec<Option<[[f64; 3]; 2]>>,
    replay: Option<usize>,
}

impl Aligner {
    /// An aligner for `w` x `h` frames that fits on copies at most `max_w` px wide (16 at least).
    pub fn new(w: usize, h: usize, mode: AlignMode, max_w: usize) -> Self {
        let k = (max_w.max(16) as f64 / w as f64).min(1.0);
        let (sw, sh) =
            if k < 1.0 { (((w as f64 * k) as usize).max(1), ((h as f64 * k) as usize).max(1)) } else { (w, h) };
        Aligner { mode, k, sw, sh, w, h, prev: None, maps: vec![], replay: None }
    }

    /// The warp each frame got so far (None: left as it came), as the inverse map of [`ops::warp_affine_inv`].
    pub fn transforms(&self) -> &[Option<[[f64; 3]; 2]>] {
        &self.maps
    }

    /// Replay the recorded warps for the same frames again, in the same order.
    pub fn rewind(&mut self) {
        self.replay = Some(0);
    }

    fn blur(&self) -> f32 {
        if self.mode == AlignMode::Ecc { 2.0 } else { 1.0 }
    }

    fn small(&self, f: &Rgb) -> Gray {
        let g = if self.k < 1.0 { area_luma(f, self.sw, self.sh) } else { luma(f) };
        ops::gaussian(&g, self.blur())
    }

    /// A map (in fitting-copy pixels) that moves no corner more than 5 % of the frame and barely shears.
    fn plausible(&self, m: &[[f64; 3]; 2]) -> bool {
        let lim = 0.05 * self.sw.max(self.sh) as f64;
        let ok = [(0.0, 0.0), (self.sw as f64, 0.0), (0.0, self.sh as f64), (self.sw as f64, self.sh as f64)]
            .iter()
            .all(|&(x, y)| {
                let (u, v) = (m[0][0] * x + m[0][1] * y + m[0][2], m[1][0] * x + m[1][1] * y + m[1][2]);
                (u - x).abs() <= lim && (v - y).abs() <= lim
            });
        ok && m.iter().flatten().all(|v| v.is_finite()) && m[0][1].abs() < 0.02 && m[1][0].abs() < 0.02
    }

    /// Align the next frame. The first frame is the reference and comes back as it is. Panics if the frame is not the
    /// aligner's size.
    pub fn align(&mut self, f: Rgb) -> Rgb {
        assert!(f.w == self.w && f.h == self.h, "frame size");
        if let Some(i) = self.replay {
            self.replay = Some(i + 1);
            return match self.maps.get(i).copied().flatten() {
                Some(m) => ops::warp_affine_inv(&f, m),
                None => f,
            };
        }
        if self.mode == AlignMode::None {
            self.maps.push(None);
            return f;
        }
        let b = self.small(&f);
        let Some(a) = self.prev.take() else {
            // the first frame is the reference
            self.prev = Some(b);
            self.maps.push(None);
            return f;
        };
        let k = self.k;
        let last = self.maps.last().copied().flatten().unwrap_or(IDENTITY);
        let to_small = |mut m: [[f64; 3]; 2]| {
            m[0][2] *= k;
            m[1][2] *= k;
            m
        };
        let fit = match self.mode {
            AlignMode::Shift => {
                let (dx, dy, resp) = ops::PhaseRef::new(&a).correlate(&b);
                (resp >= 0.05).then_some([[1.0, 0.0, dx], [0.0, 1.0, dy]])
            }
            _ => ecc_affine_from(&a, &b, None, to_small(last), 100, 1e-6),
        }
        .filter(|m| self.plausible(m));
        let map = match fit {
            Some(mut m) => {
                m[0][2] /= k;
                m[1][2] /= k;
                m
            }
            None => last,
        };
        let map = (map != IDENTITY).then_some(map);
        self.maps.push(map);
        let out = match map {
            Some(m) => ops::warp_affine_inv(&f, m),
            None => f,
        };
        // the next frame is fitted to this one as aligned; after a failed fit, to the last good one
        self.prev = Some(if fit.is_some() { if map.is_some() { self.small(&out) } else { b } } else { a });
        out
    }
}

/// Area-averaging shrink of one channel: ops::resize's INTER_AREA branch, the same sums, for one channel.
#[cfg(test)]
fn area_gray(img: &Gray, w: usize, h: usize) -> Gray {
    area_by(img.w, img.h, w, h, |i| img.v[i])
}

/// area_gray(luma(f)) without the full-size luma image: each pixel's luma is made where it is summed (the same value).
fn area_luma(f: &Rgb, w: usize, h: usize) -> Gray {
    area_by(f.w, f.h, w, h, |i| {
        let p = f.px[i];
        0.25 * p[0] + 0.6 * p[1] + 0.15 * p[2]
    })
}

/// The INTER_AREA sums over source pixels `px(index)`: each output pixel sums its covered pixels row by row, weight
/// wx·wy, in the order the plain loop does. The (pixel, weight) runs of each output column and row are worked out once.
fn area_by(iw: usize, ih: usize, w: usize, h: usize, px: impl Fn(usize) -> f32 + Sync) -> Gray {
    let mut out = vec![0f32; w * h];
    let (sx, sy) = (iw as f64 / w as f64, ih as f64 / h as f64);
    let runs = |n: usize, s: f64, len: usize| -> Vec<Vec<(usize, f64)>> {
        (0..n)
            .map(|o| {
                let (a, b) = (o as f64 * s, (o + 1) as f64 * s);
                let mut r = vec![];
                let mut i = a.floor() as usize;
                while (i as f64) < b && i < len {
                    r.push((i, (b.min(i as f64 + 1.0) - a.max(i as f64)).max(0.0)));
                    i += 1;
                }
                r
            })
            .collect()
    };
    let (xs, ys) = (runs(w, sx, iw), runs(h, sy, ih));
    out.par_chunks_mut(w).enumerate().for_each(|(oy, row)| {
        for (o, xr) in row.iter_mut().zip(&xs) {
            let mut acc = 0f64;
            let mut wsum = 0f64;
            for &(y, wy) in &ys[oy] {
                for &(x, wx) in xr {
                    let ww = wx * wy;
                    acc += px(y * iw + x) as f64 * ww;
                    wsum += ww;
                }
            }
            *o = (acc / wsum) as f32;
        }
    });
    Gray { w, h, v: out }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn area_gray_matches_rgb_resize() {
        let (w, h) = (97, 61);
        let g = Gray { w, h, v: (0..w * h).map(|i| ((i * 7919) % 1000) as f32 / 997.0).collect() };
        let r = ops::resize(&Rgb { w, h, px: g.v.iter().map(|v| [*v; 3]).collect() }, 40, 25);
        assert_eq!(area_gray(&g, 40, 25).v, r.px.iter().map(|p| p[0]).collect::<Vec<_>>());
    }
    #[test]
    fn area_luma_is_area_of_luma() {
        let (w, h) = (301, 199);
        let f = Rgb {
            w,
            h,
            px: (0..w * h).map(|i| [((i * 7919) % 1000) as f32 / 997.0, ((i * 31) % 97) as f32 / 96.0, -0.1]).collect(),
        };
        for (a, b) in [(40, 25), (150, 99), (301, 199), (7, 3)] {
            assert_eq!(area_luma(&f, a, b).v, area_gray(&luma(&f), a, b).v);
        }
    }
}
