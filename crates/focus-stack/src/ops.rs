//! Small image operations the stacker needs (OpenCV stand-ins with the same edge rules).
use crate::{Gray, Rgb};
use rayon::prelude::*;

/// OpenCV BORDER_REFLECT_101 index (…, 2, 1 | 0, 1, 2 … n-1 | n-2, …).
#[inline]
pub fn reflect101(i: isize, n: usize) -> usize {
    let n = n as isize;
    if n == 1 {
        return 0;
    }
    let p = 2 * (n - 1);
    let mut k = i.rem_euclid(p);
    if k >= n {
        k = p - k;
    }
    k as usize
}

/// Grey max filter over a (2r+1)^2 square (cv2.dilate with a square kernel, edges replicated).
pub fn dilate(g: &Gray, r: usize) -> Gray {
    let (w, h) = (g.w, g.h);
    let mut tmp = vec![0f32; w * h];
    tmp.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let (a, b) = (x.saturating_sub(r), (x + r).min(w - 1));
            *o = g.v[y * w + a..=y * w + b].iter().cloned().fold(f32::MIN, f32::max);
        }
    });
    let mut out = vec![0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let (a, b) = (y.saturating_sub(r), (y + r).min(h - 1));
        for (x, o) in row.iter_mut().enumerate() {
            *o = (a..=b).map(|yy| tmp[yy * w + x]).fold(f32::MIN, f32::max);
        }
    });
    Gray { w, h, v: out }
}

/// Separable Gaussian blur like cv2.GaussianBlur(img, (0, 0), sigma) on float images: kernel size round(8 sigma + 1) | 1, edges reflect-101.
pub fn gaussian(g: &Gray, sigma: f32) -> Gray {
    let r = (((sigma * 8.0 + 1.0).round() as isize) | 1) / 2;
    let mut k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let s: f32 = k.iter().sum();
    k.iter_mut().for_each(|x| *x /= s);
    sep_filter(g, &k, &k)
}

/// Resize: area averaging when shrinking (cv2.INTER_AREA), bilinear when growing.
pub fn resize(img: &Rgb, w: usize, h: usize) -> Rgb {
    if (w, h) == (img.w, img.h) {
        return img.clone();
    }
    let mut out = Rgb::new(w, h);
    let (sx, sy) = (img.w as f64 / w as f64, img.h as f64 / h as f64);
    if sx >= 1.0 && sy >= 1.0 {
        out.px.par_chunks_mut(w).enumerate().for_each(|(oy, row)| {
            let (y0, y1) = (oy as f64 * sy, (oy + 1) as f64 * sy);
            for (ox, o) in row.iter_mut().enumerate() {
                let (x0, x1) = (ox as f64 * sx, (ox + 1) as f64 * sx);
                let mut acc = [0f64; 3];
                let mut wsum = 0f64;
                let mut y = y0.floor() as usize;
                while (y as f64) < y1 && y < img.h {
                    let wy = (y1.min(y as f64 + 1.0) - y0.max(y as f64)).max(0.0);
                    let mut x = x0.floor() as usize;
                    while (x as f64) < x1 && x < img.w {
                        let wx = (x1.min(x as f64 + 1.0) - x0.max(x as f64)).max(0.0);
                        let p = img.at(x, y);
                        let ww = wx * wy;
                        for c in 0..3 {
                            acc[c] += p[c] as f64 * ww;
                        }
                        wsum += ww;
                        x += 1;
                    }
                    y += 1;
                }
                *o = [(acc[0] / wsum) as f32, (acc[1] / wsum) as f32, (acc[2] / wsum) as f32];
            }
        });
    } else {
        out.px.par_chunks_mut(w).enumerate().for_each(|(oy, row)| {
            let fy = ((oy as f64 + 0.5) * sy - 0.5).clamp(0.0, (img.h - 1) as f64);
            let (y0, ty) = (fy.floor() as usize, (fy - fy.floor()) as f32);
            let y1 = (y0 + 1).min(img.h - 1);
            for (ox, o) in row.iter_mut().enumerate() {
                let fx = ((ox as f64 + 0.5) * sx - 0.5).clamp(0.0, (img.w - 1) as f64);
                let (x0, tx) = (fx.floor() as usize, (fx - fx.floor()) as f32);
                let x1 = (x0 + 1).min(img.w - 1);
                let (a, b, c, d) = (img.at(x0, y0), img.at(x1, y0), img.at(x0, y1), img.at(x1, y1));
                for k in 0..3 {
                    o[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
                }
            }
        });
    }
    out
}

/// Percentile (0..100) of a sample of values, linear interpolation like numpy's default.
pub fn percentile(v: &mut [f32], q: f64) -> f32 {
    // numpy's linear percentile; selection instead of a full sort (same answer, O(n))
    if v.is_empty() {
        return 0.0;
    }
    let cmp = |a: &f32, b: &f32| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal);
    let pos = q / 100.0 * (v.len() - 1) as f64;
    let (i, t) = (pos.floor() as usize, (pos - pos.floor()) as f32);
    let n = v.len();
    let (_, vi, rest) = v.select_nth_unstable_by(i.min(n - 1), cmp);
    let vi = *vi;
    if i + 1 >= n {
        return vi;
    }
    let vj = rest.iter().cloned().min_by(cmp).unwrap_or(vi); // the next order statistic is the smallest of the upper part
    vi * (1.0 - t) + vj * t
}

// ------------------------------------------------------------------ filters, pyramid, warp, FFT

/// Separable 1-D kernels applied with reflect-101 edges (cv2.sepFilter2D).
pub fn sep_filter(g: &Gray, kx: &[f32], ky: &[f32]) -> Gray {
    let (w, h) = (g.w, g.h);
    let (rx, ry) = (kx.len() / 2, ky.len() / 2);
    // long kernels (the depth map's smoothing) filter each row once first; see banded
    let v = banded(
        w,
        h,
        (ky.len() > 32).then_some(h),
        |y, taps| {
            taps.extend(ky.iter().enumerate().map(|(i, k)| (*k, reflect101(y as isize + i as isize - ry as isize, h))))
        },
        |y, dst, pad| {
            pad_row(&g.v[y * w..(y + 1) * w], rx, pad);
            for (i, kv) in kx.iter().enumerate() {
                for (o, v) in dst.iter_mut().zip(&pad[i..i + w]) {
                    *o += kv * v;
                }
            }
        },
        |_, _| {},
    );
    Gray { w, h, v }
}

/// A row with `r` reflect-101 pixels added at each end.
fn pad_row(src: &[f32], r: usize, pad: &mut Vec<f32>) {
    let w = src.len();
    pad.clear();
    pad.extend((0..r).map(|i| src[reflect101(i as isize - r as isize, w)]));
    pad.extend_from_slice(src);
    pad.extend((w..w + r).map(|i| src[reflect101(i as isize, w)]));
}

/// The separable filters' engine. Bands of output rows (`ow` wide, `oh` of them) run in parallel. `vtaps(y, taps)` lists
/// output row y's vertical taps in kernel order as (weight, source row), leaving out rows known to be all zero;
/// `hrow(src, dst, pad)` adds the horizontal filter of a source row into `dst` (zeroed, `ow` wide). Each band filters
/// the source rows it needs once, into a small cache-sized buffer, then adds them up one tap at a time. `fin(y, row)` then
/// finishes each output row while it is in cache. Every pixel
/// sums its taps in kernel order from 0, as a straight per-pixel loop does; a left-out tap adds an exact zero, which
/// changes no sum that starts from +0 (it can never be -0), so results are bit for bit those of the plain filter.
fn banded(
    ow: usize,
    oh: usize,
    whole: Option<usize>,
    vtaps: impl Fn(usize, &mut Vec<(f32, usize)>) + Sync,
    hrow: impl Fn(usize, &mut [f32], &mut Vec<f32>) + Sync,
    fin: impl Fn(usize, &mut [f32]) + Sync,
) -> Vec<f32> {
    let band_rows = 64; // 64 rows plus the kernel's reach stay in a core's L2 cache
    let mut out = vec![0f32; ow * oh];
    if ow == 0 {
        return out;
    }
    if let Some(src_rows) = whole {
        // a long kernel: each band would filter many more rows than it makes, so every source row is filtered once, into
        // a whole-image buffer, and the taps are added in strips of columns whose rows stay in cache
        let mut all = vec![0f32; src_rows * ow];
        all.par_chunks_mut(ow).enumerate().for_each_init(Vec::new, |pad, (s, dst)| hrow(s, dst, pad));
        out.par_chunks_mut(band_rows * ow).enumerate().for_each(|(band, dst)| {
            let (y0, rows) = (band * band_rows, dst.len() / ow);
            let mut taps = Vec::new();
            let mut starts = Vec::with_capacity(rows + 1);
            for r in 0..rows {
                starts.push(taps.len());
                vtaps(y0 + r, &mut taps);
            }
            starts.push(taps.len());
            const STRIP: usize = 256;
            for x0 in (0..ow).step_by(STRIP) {
                let x1 = (x0 + STRIP).min(ow);
                for r in 0..rows {
                    let o = &mut dst[r * ow + x0..r * ow + x1];
                    for &(kv, s) in &taps[starts[r]..starts[r + 1]] {
                        for (a, v) in o.iter_mut().zip(&all[s * ow + x0..s * ow + x1]) {
                            *a += kv * v;
                        }
                    }
                }
            }
            for r in 0..rows {
                fin(y0 + r, &mut dst[r * ow..(r + 1) * ow]);
            }
        });
        return out;
    }
    out.par_chunks_mut(band_rows * ow).enumerate().for_each(|(band, dst)| {
        let y0 = band * band_rows;
        let rows = dst.len() / ow;
        let mut taps = Vec::new();
        let mut starts = Vec::with_capacity(rows + 1);
        for r in 0..rows {
            starts.push(taps.len());
            vtaps(y0 + r, &mut taps);
        }
        starts.push(taps.len());
        // source rows this band needs (reflected at the image edges), each filtered once
        let (lo, hi) = taps.iter().fold((usize::MAX, 0), |(a, b), t| (a.min(t.1), b.max(t.1)));
        let lo = lo.min(hi);
        let mut slot = vec![usize::MAX; hi - lo + 1];
        let mut n = 0;
        for t in &taps {
            if slot[t.1 - lo] == usize::MAX {
                slot[t.1 - lo] = n;
                n += 1;
            }
        }
        let mut tmp = vec![0f32; n * ow];
        let mut pad = Vec::new();
        for (s, k) in slot.iter().enumerate() {
            if *k != usize::MAX {
                hrow(lo + s, &mut tmp[k * ow..(k + 1) * ow], &mut pad);
            }
        }
        for r in 0..rows {
            let o = &mut dst[r * ow..(r + 1) * ow];
            for &(kv, s) in &taps[starts[r]..starts[r + 1]] {
                let k = slot[s - lo];
                for (a, v) in o.iter_mut().zip(&tmp[k * ow..(k + 1) * ow]) {
                    *a += kv * v;
                }
            }
            fin(y0 + r, o);
        }
    });
    out
}

/// cv2.Laplacian(g, CV_32F, ksize=3): kernel [2 0 2; 0 -8 0; 2 0 2].
pub fn laplacian3(g: &Gray) -> Gray {
    let (w, h) = (g.w, g.h);
    let at = |x: isize, y: isize| g.v[reflect101(y, h) * w + reflect101(x, w)];
    let mut v = vec![0f32; w * h];
    v.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let yi = y as isize;
        let (up, mid, dn) = (reflect101(yi - 1, h) * w, y * w, reflect101(yi + 1, h) * w);
        for (x, o) in row.iter_mut().enumerate() {
            if x >= 1 && x + 1 < w {
                let g = &g.v;
                *o = 2.0 * (g[up + x - 1] + g[up + x + 1] + g[dn + x - 1] + g[dn + x + 1]) - 8.0 * g[mid + x];
            } else {
                let x = x as isize;
                *o = 2.0 * (at(x - 1, yi - 1) + at(x + 1, yi - 1) + at(x - 1, yi + 1) + at(x + 1, yi + 1))
                    - 8.0 * at(x, yi);
            }
        }
    });
    Gray { w, h, v }
}

/// cv2.Sobel ksize 3 in x and y.
pub fn sobel(g: &Gray) -> (Gray, Gray) {
    (sep_filter(g, &[-1.0, 0.0, 1.0], &[1.0, 2.0, 1.0]), sep_filter(g, &[1.0, 2.0, 1.0], &[-1.0, 0.0, 1.0]))
}

/// Grey min filter over a (2r+1)^2 square (cv2.erode; outside the image does not count).
pub fn erode(g: &Gray, r: usize) -> Gray {
    let neg = Gray { w: g.w, h: g.h, v: g.v.par_iter().map(|x| -x).collect() };
    let mut d = dilate(&neg, r);
    drop(neg);
    d.v.par_iter_mut().for_each(|x| *x = -*x);
    d
}

/// 5x5 median (cv2.medianBlur(float, 5): edges replicated).
pub fn median5(g: &Gray) -> Gray {
    let (w, h) = (g.w, g.h);
    let mut v = vec![0f32; w * h];
    v.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let mut win = [0f32; 25];
        for (x, o) in row.iter_mut().enumerate() {
            let mut k = 0;
            for dy in -2..=2isize {
                for dx in -2..=2isize {
                    let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                    let xx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                    win[k] = g.v[yy * w + xx];
                    k += 1;
                }
            }
            win.select_nth_unstable_by(12, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            *o = win[12];
        }
    });
    Gray { w, h, v }
}

const PYR: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];

/// cv2.pyrDown on one channel: 5-tap Gaussian, reflect-101, keep even rows and columns (only those are filtered).
pub fn pyr_down(g: &Gray) -> Gray {
    let (w, h) = (g.w, g.h);
    let (w2, h2) = (w.div_ceil(2), h.div_ceil(2));
    let v = banded(
        w2,
        h2,
        None,
        |y, taps| taps.extend(PYR.iter().enumerate().map(|(i, k)| (*k, reflect101((2 * y + i) as isize - 2, h)))),
        |y, dst, pad| {
            pad_row(&g.v[y * w..(y + 1) * w], 2, pad);
            for (x, o) in dst.iter_mut().enumerate() {
                let p = &pad[2 * x..2 * x + 5];
                for i in 0..5 {
                    *o += PYR[i] * p[i];
                }
            }
        },
        |_, _| {},
    );
    Gray { w: w2, h: h2, v }
}

/// cv2.pyrUp on one channel to (w, h): zero-insert upsample, 5-tap Gaussian x4. The inserted zeros are left out of
/// the sums (odd rows entirely; odd columns in the interior), which changes nothing (see `banded`).
pub fn pyr_up(g: &Gray, w: usize, h: usize) -> Gray {
    Gray { w, h, v: pyr_up_then(g, w, h, |_, _| {}) }
}

/// The Laplacian band `cur` minus pyr_up(dn), made as the up-sampled rows come out (no second pass, no extra buffer).
pub(crate) fn minus_pyr_up(cur: &Gray, dn: &Gray) -> Gray {
    let w = cur.w;
    Gray {
        w,
        h: cur.h,
        v: pyr_up_then(dn, w, cur.h, |y, row| {
            for (o, c) in row.iter_mut().zip(&cur.v[y * w..(y + 1) * w]) {
                *o = c - *o;
            }
        }),
    }
}

fn pyr_up_then(g: &Gray, w: usize, h: usize, fin: impl Fn(usize, &mut [f32]) + Sync) -> Vec<f32> {
    // source pixel (x, y) lands at (2x, 2y), times 4
    let (gw, gh) = (g.w.min(w.div_ceil(2)), g.h.min(h.div_ceil(2)));
    banded(
        w,
        h,
        None,
        |y, taps| {
            taps.extend(PYR.iter().enumerate().filter_map(|(i, k)| {
                let s = reflect101((y + i) as isize - 2, h);
                (s % 2 == 0 && s / 2 < gh).then_some((*k, s / 2))
            }))
        },
        |j, dst, pad| {
            // row 2j of the zero-inserted image, padded by 2
            pad.clear();
            pad.resize(w + 4, 0.0);
            let src = &g.v[j * g.w..j * g.w + gw];
            for (m, v) in src.iter().enumerate() {
                if 2 * m < w {
                    pad[2 * m + 2] = 4.0 * v;
                }
            }
            for x in (0..2).chain(w + 2..w + 4) {
                let s = reflect101(x as isize - 2, w);
                pad[x] = if s % 2 == 0 && s / 2 < gw { 4.0 * src[s / 2] } else { 0.0 };
            }
            for (x, o) in dst.iter_mut().enumerate() {
                let p = &pad[x..x + 5];
                if x < 2 || x + 2 >= w {
                    for i in 0..5 {
                        *o += PYR[i] * p[i];
                    }
                } else if x % 2 == 0 {
                    *o += PYR[0] * p[0];
                    *o += PYR[2] * p[2];
                    *o += PYR[4] * p[4];
                } else {
                    *o += PYR[1] * p[1];
                    *o += PYR[3] * p[3];
                }
            }
        },
        fin,
    )
}

/// Bicubic weight (OpenCV, a = -0.75).
#[inline]
fn cubic(t: f32) -> [f32; 4] {
    const A: f32 = -0.75;
    let w0 = ((A * (t + 1.0) - 5.0 * A) * (t + 1.0) + 8.0 * A) * (t + 1.0) - 4.0 * A;
    let w1 = ((A + 2.0) * t - (A + 3.0)) * t * t + 1.0;
    let w2 = ((A + 2.0) * (1.0 - t) - (A + 3.0)) * (1.0 - t) * (1.0 - t) + 1.0;
    [w0, w1, w2, 1.0 - w0 - w1 - w2]
}

/// OpenCV BORDER_REFLECT index (…, 1, 0 | 0, 1, … n-1 | n-1, n-2 …).
#[inline]
pub fn reflect(i: isize, n: usize) -> usize {
    let n = n as isize;
    let p = 2 * n;
    let mut k = i.rem_euclid(p);
    if k >= n {
        k = p - 1 - k;
    }
    k as usize
}

/// cv2.warpAffine(img, M, size, INTER_CUBIC | WARP_INVERSE_MAP, BORDER_REFLECT): output (x, y) samples the source at M·(x, y, 1).
pub fn warp_affine_inv(img: &Rgb, m: [[f64; 3]; 2]) -> Rgb {
    let (w, h) = (img.w, img.h);
    let mut out = Rgb::new(w, h);
    out.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            let sx = m[0][0] * x as f64 + m[0][1] * y as f64 + m[0][2];
            let sy = m[1][0] * x as f64 + m[1][1] * y as f64 + m[1][2];
            let (fx, fy) = (floor(sx), floor(sy));
            let (x0, y0) = (fx as isize, fy as isize);
            let (wx, wy) = (cubic((sx - fx) as f32), cubic((sy - fy) as f32));
            let mut acc = [0f32; 3];
            if x0 >= 1 && y0 >= 1 && x0 + 2 < w as isize && y0 + 2 < h as isize {
                // all 16 taps inside: no edge rule (same sums, same order)
                let base = (y0 - 1) as usize * w + (x0 - 1) as usize;
                for (j, wyj) in wy.iter().enumerate() {
                    let r = &img.px[base + j * w..base + j * w + 4];
                    for (i, wxi) in wx.iter().enumerate() {
                        let k = wxi * wyj;
                        for c in 0..3 {
                            acc[c] += k * r[i][c];
                        }
                    }
                }
                *o = acc;
                continue;
            }
            for (j, wyj) in wy.iter().enumerate() {
                let yy = reflect(y0 - 1 + j as isize, h);
                for (i, wxi) in wx.iter().enumerate() {
                    let p = img.px[yy * w + reflect(x0 - 1 + i as isize, w)];
                    let k = wxi * wyj;
                    for c in 0..3 {
                        acc[c] += k * p[c];
                    }
                }
            }
            *o = acc;
        }
    });
    out
}

/// f64::floor without the libm call (x86-64's baseline has no rounding instruction); the same value for every input.
#[inline]
pub(crate) fn floor(x: f64) -> f64 {
    if x.is_nan() || x.abs() >= 4.0e15 {
        return x.floor();
    } // NaN, infinities, values with no fraction bits
    let t = x as i64 as f64; // rounds toward zero
    if t > x {
        t - 1.0
    } else if t == x {
        x
    } else {
        t
    } // `x` keeps -0.0
}

/// Forward affine M (dst = M·src) -> the inverse map warp_affine_inv needs.
pub fn invert_affine(m: [[f64; 3]; 2]) -> [[f64; 3]; 2] {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    let (a, b, c, d) = (m[1][1] / det, -m[0][1] / det, -m[1][0] / det, m[0][0] / det);
    [[a, b, -(a * m[0][2] + b * m[1][2])], [c, d, -(c * m[0][2] + d * m[1][2])]]
}

/// cv2.phaseCorrelate(a, b, hanning window): the shift of b against a (dx, dy) and the peak response.
pub fn phase_correlate(a: &Gray, b: &Gray) -> (f64, f64, f64) {
    PhaseRef::new(a).correlate(b)
}

/// cv2.phaseCorrelate against one reference image, many times: the window and the reference's spectrum are made once,
/// and the 2-D FFTs run rows and columns on all cores.
pub struct PhaseRef {
    w: usize,
    h: usize,
    win: Vec<f32>,
    fa: Vec<rustfft::num_complex::Complex<f64>>,
}

impl PhaseRef {
    /// The window and the spectrum of the reference image `a`.
    pub fn new(a: &Gray) -> Self {
        let (w, h) = (a.w, a.h);
        let hx: Vec<f32> =
            (0..w).map(|x| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * x as f32 / (w as f32 - 1.0)).cos()).collect();
        let hy: Vec<f32> =
            (0..h).map(|y| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * y as f32 / (h as f32 - 1.0)).cos()).collect();
        let win: Vec<f32> = hy.iter().flat_map(|yv| hx.iter().map(move |x| x * yv)).collect();
        let mut r = PhaseRef { w, h, win, fa: vec![] };
        r.fa = r.fft2(r.windowed(a), false);
        r
    }
    fn windowed(&self, g: &Gray) -> Vec<rustfft::num_complex::Complex<f64>> {
        g.v.par_iter().zip(&self.win).map(|(v, k)| rustfft::num_complex::Complex::new((v * k) as f64, 0.0)).collect()
    }
    fn fft2(
        &self,
        mut d: Vec<rustfft::num_complex::Complex<f64>>,
        inverse: bool,
    ) -> Vec<rustfft::num_complex::Complex<f64>> {
        let (w, h) = (self.w, self.h);
        let mut planner = rustfft::FftPlanner::<f64>::new();
        let (fr, fc) = if inverse {
            (planner.plan_fft_inverse(w), planner.plan_fft_inverse(h))
        } else {
            (planner.plan_fft_forward(w), planner.plan_fft_forward(h))
        };
        d.par_chunks_mut(w).for_each(|row| fr.process(row));
        let mut t: Vec<rustfft::num_complex::Complex<f64>> =
            (0..w * h).into_par_iter().map(|i| d[(i % h) * w + i / h]).collect(); // transpose: columns become rows
        t.par_chunks_mut(h).for_each(|col| fc.process(col));
        d.par_iter_mut().enumerate().for_each(|(i, v)| *v = t[(i % w) * h + i / w]);
        d
    }
    /// The shift of `b` (the reference's size) against the reference (dx, dy), and the peak response.
    pub fn correlate(&self, b: &Gray) -> (f64, f64, f64) {
        use rustfft::num_complex::Complex;
        let (w, h) = (self.w, self.h);
        let fb = self.fft2(self.windowed(b), false);
        let cross: Vec<Complex<f64>> = self
            .fa
            .par_iter()
            .zip(&fb)
            .map(|(p, q)| {
                let c = q * p.conj();
                let n = c.norm();
                if n > 1e-20 { c / n } else { Complex::new(0.0, 0.0) }
            })
            .collect();
        let r = self.fft2(cross, true);
        let n = (w * h) as f64;
        let (mut bi, mut bv) = (0usize, f64::MIN);
        for (i, c) in r.iter().enumerate() {
            if c.re > bv {
                bv = c.re;
                bi = i;
            }
        }
        let (px, py) = ((bi % w) as isize, (bi / w) as isize);
        // 5x5 weighted centroid round the peak (as OpenCV does)
        let (mut sx, mut sy, mut sw) = (0.0, 0.0, 0.0);
        for dy in -2..=2isize {
            for dx in -2..=2isize {
                let (xx, yy) = ((px + dx).rem_euclid(w as isize) as usize, (py + dy).rem_euclid(h as isize) as usize);
                let v = r[yy * w + xx].re / n;
                sx += v * (px + dx) as f64;
                sy += v * (py + dy) as f64;
                sw += v;
            }
        }
        let (mut cx, mut cy) = (sx / sw, sy / sw);
        if cx > w as f64 / 2.0 {
            cx -= w as f64;
        }
        if cy > h as f64 / 2.0 {
            cy -= h as f64;
        }
        (cx, cy, sw)
    }
}

/// 8-connected components of a 0/1 mask: label image (0 = background) and pixel counts per label.
pub fn components(mask: &[u8], w: usize, h: usize) -> (Vec<u32>, Vec<usize>) {
    let mut lab = vec![0u32; w * h];
    let mut sizes = vec![0usize];
    let mut stack = vec![];
    for start in 0..w * h {
        if mask[start] == 0 || lab[start] != 0 {
            continue;
        }
        let id = sizes.len() as u32;
        sizes.push(0);
        lab[start] = id;
        stack.push(start);
        while let Some(i) = stack.pop() {
            sizes[id as usize] += 1;
            let (x, y) = ((i % w) as isize, (i / w) as isize);
            for dy in -1..=1isize {
                for dx in -1..=1isize {
                    let (xx, yy) = (x + dx, y + dy);
                    if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if mask[j] != 0 && lab[j] == 0 {
                        lab[j] = id;
                        stack.push(j);
                    }
                }
            }
        }
    }
    (lab, sizes)
}

/// Channel `c` (0, 1 or 2) as a grey image.
pub fn channel(img: &Rgb, c: usize) -> Gray {
    Gray { w: img.w, h: img.h, v: img.px.par_iter().map(|p| p[c]).collect() }
}
/// The three channels at once (one pass over the image).
pub(crate) fn channels(img: &Rgb) -> [Gray; 3] {
    let n = img.px.len();
    let mut v: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0f32; n]);
    let [r, g, b] = &mut v;
    const C: usize = 1 << 14;
    r.par_chunks_mut(C).zip(g.par_chunks_mut(C)).zip(b.par_chunks_mut(C)).zip(img.px.par_chunks(C)).for_each(
        |(((r, g), b), p)| {
            for i in 0..p.len() {
                r[i] = p[i][0];
                g[i] = p[i][1];
                b[i] = p[i][2];
            }
        },
    );
    v.map(|v| Gray { w: img.w, h: img.h, v })
}
/// Three channels as one RGB image.
pub fn from_channels(r: &Gray, g: &Gray, b: &Gray) -> Rgb {
    Rgb { w: r.w, h: r.h, px: r.v.par_iter().zip(&g.v).zip(&b.v).map(|((a, b), c)| [*a, *b, *c]).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_separable_filter_is_bit_identical() {
        let (w, h) = (53, 37);
        let g = Gray { w, h, v: (0..w * h).map(|i| ((i * 7919) % 1000) as f32 / 997.0).collect() };
        let (kx, ky) = ([0.1f32, 0.2, 0.4, 0.2, 0.1], [0.25f32, 0.5, 0.25]);
        let (rx, ry) = (2isize, 1isize);
        let tmp: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                kx.iter().enumerate().map(|(j, k)| k * g.v[y * w + reflect101(x as isize + j as isize - rx, w)]).sum()
            })
            .collect();
        let want: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                ky.iter().enumerate().map(|(j, k)| k * tmp[reflect101(y as isize + j as isize - ry, h) * w + x]).sum()
            })
            .collect();
        assert_eq!(sep_filter(&g, &kx, &ky).v, want);
    }
    #[test]
    fn long_kernel_filter_is_bit_identical() {
        // longer than the image too: reflect-101 wraps more than once
        let (w, h) = (300, 37);
        let g = Gray { w, h, v: (0..w * h).map(|i| ((i * 7919) % 1000) as f32 / 997.0).collect() };
        for (lx, ly) in [(41usize, 67usize), (5, 101), (667, 35)] {
            let k = |n: usize| (0..n).map(|i| 1.0 / (1.0 + (i as f32 - (n / 2) as f32).abs())).collect::<Vec<f32>>();
            let (kx, ky) = (k(lx), k(ly));
            let (rx, ry) = ((lx / 2) as isize, (ly / 2) as isize);
            let tmp: Vec<f32> = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    kx.iter()
                        .enumerate()
                        .fold(0.0, |s, (j, k)| s + k * g.v[y * w + reflect101(x as isize + j as isize - rx, w)])
                })
                .collect();
            let want: Vec<f32> = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    ky.iter()
                        .enumerate()
                        .fold(0.0, |s, (j, k)| s + k * tmp[reflect101(y as isize + j as isize - ry, h) * w + x])
                })
                .collect();
            assert_eq!(sep_filter(&g, &kx, &ky).v, want, "{lx}x{ly}");
        }
    }
    /// The shortcut pyramid, Laplacian, warp and floor against their plain definitions, bit for bit, on awkward sizes.
    #[test]
    fn fast_paths_are_bit_identical() {
        let img = |w: usize, h: usize| Gray {
            w,
            h,
            v: (0..w * h)
                .map(|i| (((i * 7919) % 1000) as f32 / 997.0 - 0.3) * if i % 11 == 0 { -0.0 } else { 1.0 })
                .collect(),
        };
        for (w, h) in [(1, 1), (2, 3), (3, 2), (4, 4), (5, 7), (9, 6), (64, 1), (1, 65), (131, 70), (257, 129)] {
            let g = img(w, h);
            // pyrDown: full filter, keep even rows and columns
            let b = sep_filter(&g, &PYR, &PYR);
            let (w2, h2) = (w.div_ceil(2), h.div_ceil(2));
            let want: Vec<f32> = (0..w2 * h2).map(|i| b.v[(2 * (i / w2)) * w + 2 * (i % w2)]).collect();
            assert_eq!(bits(&pyr_down(&g).v), bits(&want), "pyr_down {w}x{h}");
            // pyrUp: zero-insert, full filter
            for (uw, uh) in
                [(2 * w, 2 * h), ((2 * w).saturating_sub(1).max(1), (2 * h).saturating_sub(1).max(1)), (2 * w + 3, h)]
            {
                let mut up = vec![0f32; uw * uh];
                for y in 0..h.min(uh.div_ceil(2)) {
                    for x in 0..w.min(uw.div_ceil(2)) {
                        up[(2 * y) * uw + 2 * x] = 4.0 * g.v[y * w + x];
                    }
                }
                let want = sep_filter(&Gray { w: uw, h: uh, v: up }, &PYR, &PYR);
                assert_eq!(bits(&pyr_up(&g, uw, uh).v), bits(&want.v), "pyr_up {w}x{h} -> {uw}x{uh}");
                let cur = img(uw, uh);
                let minus: Vec<f32> = cur.v.iter().zip(&want.v).map(|(a, b)| a - b).collect();
                assert_eq!(bits(&minus_pyr_up(&cur, &g).v), bits(&minus), "minus_pyr_up {w}x{h} -> {uw}x{uh}");
            }
            let at = |x: isize, y: isize| g.v[reflect101(y, h) * w + reflect101(x, w)];
            let want: Vec<f32> = (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as isize, (i / w) as isize);
                    2.0 * (at(x - 1, y - 1) + at(x + 1, y - 1) + at(x - 1, y + 1) + at(x + 1, y + 1)) - 8.0 * at(x, y)
                })
                .collect();
            assert_eq!(bits(&laplacian3(&g).v), bits(&want), "laplacian3 {w}x{h}");
            let rgb =
                Rgb { w, h, px: g.v.iter().enumerate().map(|(i, v)| [*v, v * 0.5 + 0.1, (i % 3) as f32]).collect() };
            for m in [
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                [[1.01, 0.003, -1.7], [-0.002, 0.99, 2.3]],
                [[0.5, 0.0, 30.0], [0.0, 2.0, -9.5]],
            ] {
                let want: Vec<[f32; 3]> = (0..w * h)
                    .map(|i| {
                        let (x, y) = ((i % w) as f64, (i / w) as f64);
                        let (sx, sy) = (m[0][0] * x + m[0][1] * y + m[0][2], m[1][0] * x + m[1][1] * y + m[1][2]);
                        let (wx, wy) = (cubic((sx - sx.floor()) as f32), cubic((sy - sy.floor()) as f32));
                        let mut acc = [0f32; 3];
                        for (j, wyj) in wy.iter().enumerate() {
                            for (k, wxi) in wx.iter().enumerate() {
                                let p = rgb.px[reflect(sy.floor() as isize - 1 + j as isize, h) * w
                                    + reflect(sx.floor() as isize - 1 + k as isize, w)];
                                for c in 0..3 {
                                    acc[c] += wxi * wyj * p[c];
                                }
                            }
                        }
                        acc
                    })
                    .collect();
                assert_eq!(
                    warp_affine_inv(&rgb, m).px.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    want.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>(),
                    "warp {w}x{h} {m:?}"
                );
            }
        }
        for x in [
            0.0,
            -0.0,
            0.5,
            -0.5,
            1.0,
            -1.0,
            1e-300,
            -1e-300,
            2.999999,
            -2.000001,
            4.5e15,
            -4.5e15,
            1e300,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN_POSITIVE,
        ] {
            assert_eq!(floor(x).to_bits(), x.floor().to_bits(), "floor {x}");
        }
        assert!(floor(f64::NAN).is_nan());
    }
    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }
    #[test]
    fn reflect_like_opencv() {
        let r: Vec<usize> = (-3..8).map(|i| reflect101(i, 5)).collect();
        assert_eq!(r, vec![3, 2, 1, 0, 1, 2, 3, 4, 3, 2, 1]);
    }
    #[test]
    fn area_resize_averages() {
        let mut img = Rgb::new(4, 2);
        for (i, p) in img.px.iter_mut().enumerate() {
            *p = [i as f32; 3];
        }
        let r = resize(&img, 2, 1);
        assert_eq!(r.px, vec![[2.5; 3], [4.5; 3]]);
    }
}
