//! Fusion of aligned focus slices (linear RGB). Each method is a small state machine fed one frame at a time, so the
//! streaming [`Stacker`](crate::Stacker) and the batch functions run the same code. Sums over frames run in frame
//! order from zero, so results do not depend on the number of cores or on how frames are batched.
use crate::{Gray, Rgb, luma, ops, sharpness};
use rayon::prelude::*;

/// Fusion method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Laplacian-pyramid fusion with soft selection; one pass. The default.
    Pmax,
    /// Depth map: each pixel from its sharpest slice; two passes.
    Dmap,
    /// Pmax at depth jumps, Dmap elsewhere; two passes.
    Hybrid,
    /// Pmax with each bright highlight taken whole from its sharpest slice.
    Hl,
}

/// Fuse focus slices (linear RGB) into one image. Default: the pyramid (Pmax) with soft selection, power 1.5.
/// Panics if the frames differ in size (use [`Stacker`](crate::Stacker) for errors instead).
pub fn stack(frames: &[Rgb], method: Method) -> Rgb {
    if frames.len() == 1 {
        return frames[0].clone();
    }
    let mut s = crate::Stacker::new(frames[0].w, frames[0].h, crate::Options { method, ..Default::default() })
        .expect("frame size");
    loop {
        s.add_frames(frames).expect("frame");
        if s.end_pass().expect("pass") == crate::Pass::Done {
            break;
        }
    }
    s.finish().expect("finish")
}

/// Depth-map stacking: each pixel from the slice where it is sharpest, with a smoothed depth so flat areas stay clean.
/// Returns (image, depth in slice units, confidence).
pub fn stack_dmap(frames: &[Rgb]) -> (Rgb, Gray, Gray) {
    let mut d = Dmap::new(frames[0].w, frames[0].h, 1.2);
    d.add_many(frames);
    d.end_pass();
    for (k, f) in frames.iter().enumerate() {
        d.compose(k, f);
    }
    d.finish()
}

/// Laplacian-pyramid fusion with soft selection by local detail energy.
pub fn stack_pmax(frames: &[Rgb], levels: usize, power: f32) -> Rgb {
    if frames.len() == 1 {
        return frames[0].clone();
    }
    let mut p = Pmax::new(frames[0].w, frames[0].h, levels, power, 1.2);
    p.add_many(frames);
    p.finish()
}

/// Highlight-safe pyramid (polished metal, glass): each bright reflection is taken whole from the slice where it is
/// sharpest.
pub fn stack_hl(frames: &[Rgb], levels: usize, power: f32, thr: f32, rim: usize) -> Rgb {
    let mut p = Pmax::new(frames[0].w, frames[0].h, levels, power, 1.2);
    let mut h = Hl::new(frames[0].w, frames[0].h, thr, rim, 1.2);
    p.add_many(frames);
    for f in frames {
        h.add(f);
    }
    if !h.end_pass(p.finish()) {
        return h.finish();
    }
    h.pick_many(frames);
    h.finish()
}

// ------------------------------------------------------------------------------------------------ Pmax

/// Laplacian-pyramid accumulators: per level Σ lap·w (3 channels) and Σ w in f32, the base level, and the running
/// per-channel min / max for the halo clamp. About 45 bytes per output pixel, whatever the number of frames.
pub(crate) struct Pmax {
    w: usize,
    h: usize,
    levels: usize,
    power: f32,
    blur: f32,
    n: usize,
    first: Option<Rgb>,
    num: Vec<[Vec<f32>; 3]>,
    den: Vec<Vec<f32>>,
    sizes: Vec<(usize, usize)>,
    base: [Vec<f32>; 3],
    wb: Vec<f32>,
    bsize: (usize, usize),
    lo: [Vec<f32>; 3],
    hi: [Vec<f32>; 3],
}

impl Pmax {
    pub(crate) fn new(w: usize, h: usize, levels: usize, power: f32, blur: f32) -> Self {
        let levels = levels.min(((w.min(h) as f64).log2() as usize).saturating_sub(4)).max(1);
        let mut sizes = vec![];
        let (mut lw, mut lh) = (w, h);
        for _ in 0..levels {
            sizes.push((lw, lh));
            (lw, lh) = (lw.div_ceil(2), lh.div_ceil(2));
        }
        let z = |n: usize| vec![0f32; n];
        Pmax {
            w,
            h,
            levels,
            power,
            blur,
            n: 0,
            first: None,
            num: sizes.iter().map(|(a, b)| std::array::from_fn(|_| z(a * b))).collect(),
            den: sizes.iter().map(|(a, b)| z(a * b)).collect(),
            base: std::array::from_fn(|_| z(lw * lh)),
            wb: z(lw * lh),
            bsize: (lw, lh),
            sizes,
            lo: std::array::from_fn(|_| vec![f32::MAX; w * h]),
            hi: std::array::from_fn(|_| vec![f32::MIN; w * h]),
        }
    }

    /// One pyramid level of one frame: the next level down, the three Laplacian bands and their detail energy.
    /// The bands are made in the level's own buffers (cur − up, one channel at a time), so a level costs little more
    /// than itself.
    fn level(cur: [Gray; 3], l: usize) -> ([Gray; 3], [Gray; 3], Gray) {
        // one channel at a time: its band is cur - pyr_up(pyr_down(cur)), and cur is freed once the band is made
        let step = |c: Gray| {
            let d = ops::pyr_down(&c);
            (ops::minus_pyr_up(&c, &d), d)
        };
        let [c0, c1, c2] = cur;
        let ((l0, d0), (l1, d1), (l2, d2)) = (step(c0), step(c1), step(c2));
        let (dn, lap) = ([d0, d1, d2], [l0, l1, l2]);
        let lu = Gray {
            w: lap[0].w,
            h: lap[0].h,
            v: (0..lap[0].v.len())
                .into_par_iter()
                .map(|i| {
                    let v = 0.25 * lap[0].v[i] + 0.6 * lap[1].v[i] + 0.15 * lap[2].v[i];
                    v * v
                })
                .collect(),
        };
        let e = ops::gaussian(&lu, if l < 2 { 2.0 } else { 1.4 });
        (dn, lap, e)
    }

    /// The base level's weights' source: smoothed sharpness of its luma.
    fn base_energy(cur: &[Gray; 3], blur: f32) -> Gray {
        let lc = Gray {
            w: cur[0].w,
            h: cur[0].h,
            v: (0..cur[0].v.len()).map(|i| 0.25 * cur[0].v[i] + 0.6 * cur[1].v[i] + 0.15 * cur[2].v[i]).collect(),
        };
        ops::gaussian(&sharpness(&lc, blur), 2.0)
    }

    /// Count a frame and widen the range seen at each pixel (halo clamp).
    fn range(&mut self, f: &Rgb) {
        self.n += 1;
        if self.n > 1 {
            self.first = None;
        }
        // one pass over the frame for all three channels, in blocks
        const C: usize = 1 << 14;
        let ([l0, l1, l2], [h0, h1, h2]) = (&mut self.lo, &mut self.hi);
        let lo = l0.par_chunks_mut(C).zip(l1.par_chunks_mut(C)).zip(l2.par_chunks_mut(C));
        let hi = h0.par_chunks_mut(C).zip(h1.par_chunks_mut(C)).zip(h2.par_chunks_mut(C));
        lo.zip(hi).zip(f.px.par_chunks(C)).for_each(|((((l0, l1), l2), ((h0, h1), h2)), p)| {
            for (c, (l, h)) in [(l0, h0), (l1, h1), (l2, h2)].into_iter().enumerate() {
                for ((l, h), p) in l.iter_mut().zip(h.iter_mut()).zip(p) {
                    *l = l.min(p[c]);
                    *h = h.max(p[c]);
                }
            }
        });
    }

    /// range() and ops::channels() in the same pass over the frame.
    fn range_split(&mut self, f: &Rgb) -> [Gray; 3] {
        self.n += 1;
        if self.n > 1 {
            self.first = None;
        }
        const C: usize = 1 << 14;
        let mut v: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0f32; f.px.len()]);
        let [v0, v1, v2] = &mut v;
        let ([l0, l1, l2], [h0, h1, h2]) = (&mut self.lo, &mut self.hi);
        let lo = l0.par_chunks_mut(C).zip(l1.par_chunks_mut(C)).zip(l2.par_chunks_mut(C));
        let hi = h0.par_chunks_mut(C).zip(h1.par_chunks_mut(C)).zip(h2.par_chunks_mut(C));
        let out = v0.par_chunks_mut(C).zip(v1.par_chunks_mut(C)).zip(v2.par_chunks_mut(C));
        lo.zip(hi).zip(out).zip(f.px.par_chunks(C)).for_each(
            |(((((l0, l1), l2), ((h0, h1), h2)), ((v0, v1), v2)), p)| {
                for (c, ((l, h), v)) in [((l0, h0), v0), ((l1, h1), v1), ((l2, h2), v2)].into_iter().enumerate() {
                    for (((l, h), v), p) in l.iter_mut().zip(h.iter_mut()).zip(v.iter_mut()).zip(p) {
                        *l = l.min(p[c]);
                        *h = h.max(p[c]);
                        *v = p[c];
                    }
                }
            },
        );
        v.map(|v| Gray { w: f.w, h: f.h, v })
    }

    fn absorb_level(&mut self, l: usize, lap: &[Gray; 3], e: &Gray) {
        let power = self.power;
        // x^1.5 as x·√x (the default power): a fraction of pow's cost, within an ulp of it
        let sqrt = power == 1.5;
        let [n0, n1, n2] = &mut self.num[l];
        self.den[l]
            .par_iter_mut()
            .zip(n0.par_iter_mut())
            .zip(n1.par_iter_mut())
            .zip(n2.par_iter_mut())
            .enumerate()
            .for_each(|(i, (((d, a0), a1), a2))| {
                let x = e.v[i] + 1e-10;
                let wgt = if sqrt { x * x.sqrt() } else { x.powf(power) };
                *a0 += lap[0].v[i] * wgt;
                *a1 += lap[1].v[i] * wgt;
                *a2 += lap[2].v[i] * wgt;
                *d += wgt;
            });
    }

    fn absorb_base(&mut self, cur: &[Gray; 3], e: &Gray) {
        for (i, x) in e.v.iter().enumerate() {
            let wb = *x + 1e-7;
            for c in 0..3 {
                self.base[c][i] += cur[c].v[i] * wb;
            }
            self.wb[i] += wb;
        }
    }

    /// Streaming: one frame, one level at a time (only that level's bands are held).
    pub(crate) fn add(&mut self, f: &Rgb) {
        let cur = self.range_split(f);
        if self.n == 1 {
            self.first = Some(f.clone());
        }
        self.add_levels(cur);
    }

    /// add() for a frame the caller is done with: it is freed as soon as its channels are split out.
    pub(crate) fn add_owned(&mut self, f: Rgb) {
        let cur = self.range_split(&f);
        if self.n == 1 {
            self.first = Some(f);
        } else {
            drop(f);
        }
        self.add_levels(cur);
    }

    /// A second frame is on its way: the copy kept in case there is only one can go.
    pub(crate) fn forget_first(&mut self) {
        self.first = None;
    }

    fn add_levels(&mut self, mut cur: [Gray; 3]) {
        for l in 0..self.levels {
            let (dn, lap, e) = Self::level(cur, l);
            self.absorb_level(l, &lap, &e);
            cur = dn;
        }
        let e = Self::base_energy(&cur, self.blur);
        self.absorb_base(&cur, &e);
    }

    /// Batch: the pyramids of up to one frame per core at once, summed in frame order (same result as add()).
    pub(crate) fn add_many(&mut self, frames: &[Rgb]) {
        let (levels, blur) = (self.levels, self.blur);
        for chunk in frames.chunks(rayon::current_num_threads().max(1)) {
            let bands: Vec<_> = chunk
                .par_iter()
                .map(|f| {
                    let mut cur: [Gray; 3] = ops::channels(f);
                    let mut lv = Vec::with_capacity(levels);
                    for l in 0..levels {
                        let (dn, lap, e) = Self::level(cur, l);
                        lv.push((lap, e));
                        cur = dn;
                    }
                    let e = Self::base_energy(&cur, blur);
                    (lv, cur, e)
                })
                .collect();
            for (f, (lv, cur, e)) in chunk.iter().zip(bands) {
                self.range(f);
                if self.n == 1 {
                    self.first = Some(f.clone());
                }
                for (l, (lap, le)) in lv.iter().enumerate() {
                    self.absorb_level(l, lap, le);
                }
                self.absorb_base(&cur, &e);
            }
        }
    }

    pub(crate) fn finish(mut self) -> Rgb {
        if self.n == 1
            && let Some(f) = self.first.take()
        {
            return f;
        }
        let (w, h) = (self.w, self.h);
        let (bw, bh) = self.bsize;
        let mut out: [Gray; 3] = std::array::from_fn(|c| Gray {
            w: bw,
            h: bh,
            v: self.base[c].iter().zip(&self.wb).map(|(x, w)| x / w).collect(),
        });
        for l in (0..self.levels).rev() {
            let (lw, lh) = self.sizes[l];
            let den = self.den.pop().unwrap();
            let num = self.num.pop().unwrap();
            out = std::array::from_fn(|c| {
                let up = ops::pyr_up(&out[c], lw, lh);
                Gray {
                    w: lw,
                    h: lh,
                    v: up
                        .v
                        .par_iter()
                        .enumerate()
                        .map(|(i, u)| u + num[c][i] / den[i].max(f32::MIN_POSITIVE))
                        .collect(),
                }
            });
        }
        // no halos: never leave the range the camera saw there (3x3 erode of the minimum, dilate of the maximum)
        let mut res = ops::from_channels(&out[0], &out[1], &out[2]);
        drop(out);
        for c in 0..3 {
            let lo = ops::erode(&Gray { w, h, v: std::mem::take(&mut self.lo[c]) }, 1);
            let hi = ops::dilate(&Gray { w, h, v: std::mem::take(&mut self.hi[c]) }, 1);
            res.px.par_iter_mut().enumerate().for_each(|(i, p)| p[c] = p[c].clamp(lo.v[i], hi.v[i].max(lo.v[i])));
        }
        res
    }
}

// ------------------------------------------------------------------------------------------------ Dmap

/// Depth map in two passes: pass 1 keeps each slice's smoothed sharpness (4 bytes per pixel per slice: the per-pixel
/// median needs them all), pass 2 builds the image from the two slices either side of the depth.
pub(crate) struct Dmap {
    w: usize,
    h: usize,
    blur: f32,
    smooth: f32,
    e: Vec<Gray>,
    n: usize,
    z: Gray,
    conf: Gray,
    out: Vec<[f32; 3]>,
}

impl Dmap {
    pub(crate) fn new(w: usize, h: usize, blur: f32) -> Self {
        let g = || Gray { w: 0, h: 0, v: vec![] };
        Dmap { w, h, blur, smooth: (w as f32 / 250.0).max(2.0), e: vec![], n: 0, z: g(), conf: g(), out: vec![] }
    }
    fn energy(&self, f: &Rgb) -> Gray {
        ops::gaussian(&sharpness(&luma(f), self.blur), self.smooth)
    }
    pub(crate) fn add(&mut self, f: &Rgb) {
        let e = self.energy(f);
        self.e.push(e);
    }
    pub(crate) fn add_many(&mut self, frames: &[Rgb]) {
        let e: Vec<Gray> = frames.par_iter().map(|f| self.energy(f)).collect();
        self.e.extend(e);
    }

    pub(crate) fn end_pass(&mut self) {
        let e = std::mem::take(&mut self.e);
        let n = e.len();
        self.n = n;
        let (w, h, smooth) = (self.w, self.h, self.smooth);
        let mut z = vec![0f32; w * h];
        let mut conf = vec![0f32; w * h];
        z.par_iter_mut().zip(conf.par_iter_mut()).enumerate().for_each_init(
            || Vec::with_capacity(n),
            |vals, (i, (zo, co))| {
                vals.clear();
                vals.extend(e.iter().map(|g| g.v[i]));
                let (k, mx) =
                    vals.iter().enumerate().fold((0, f32::MIN), |a, (k, v)| if *v > a.1 { (k, *v) } else { a });
                let med = ops::percentile(vals, 50.0);
                *zo = k as f32;
                *co = mx / (med + 1e-12);
            },
        );
        drop(e);
        let zc = Gray { w, h, v: z.par_iter().zip(&conf).map(|(a, b)| a * b).collect() };
        let num = ops::gaussian(&zc, 4.0 * smooth);
        drop(zc);
        let den = ops::gaussian(&Gray { w, h, v: conf.clone() }, 4.0 * smooth);
        let zz = Gray {
            w,
            h,
            v: (0..w * h)
                .into_par_iter()
                .map(|i| {
                    let wz = num.v[i] / (den.v[i] + 1e-12);
                    let a = ((conf[i] - 1.5) / 3.0).clamp(0.0, 1.0);
                    a * z[i] + (1.0 - a) * wz
                })
                .collect(),
        };
        self.z = ops::median5(&zz);
        self.conf = Gray { w, h, v: conf };
        self.out = vec![[0.0; 3]; w * h];
    }

    /// Pass 2, slice k: out = slice[lo]·(1 − t) + slice[hi]·t, the first product stored when slice lo arrives.
    pub(crate) fn compose(&mut self, k: usize, f: &Rgb) {
        let n = self.n;
        self.out.par_iter_mut().zip(self.z.v.par_iter()).zip(f.px.par_iter()).for_each(|((o, zi), p)| {
            let lo = zi.floor();
            let t = zi - lo;
            let lo = (lo.max(0.0) as usize).min(n - 1);
            let hi = (lo + 1).min(n - 1);
            if lo == k {
                for c in 0..3 {
                    let a = p[c] * (1.0 - t);
                    o[c] = if hi == k { a + p[c] * t } else { a };
                }
            } else if hi == k {
                for c in 0..3 {
                    o[c] += p[c] * t;
                }
            }
        });
    }

    pub(crate) fn finish(self) -> (Rgb, Gray, Gray) {
        (Rgb { w: self.w, h: self.h, px: self.out }, self.z, self.conf)
    }
}

/// Hybrid: the pyramid where the depth jumps (edges between near and far), the depth map elsewhere.
pub(crate) fn hybrid(p: &Rgb, dm: &Rgb, z: &Gray) -> Rgb {
    let (gx, gy) = ops::sobel(z);
    let jump = Gray { w: z.w, h: z.h, v: gx.v.iter().zip(&gy.v).map(|(a, b)| (a * a + b * b).sqrt()).collect() };
    let jump = ops::gaussian(&jump, (p.w as f32 / 400.0).max(1.5));
    let mut out = Rgb::new(p.w, p.h);
    out.px.par_iter_mut().enumerate().for_each(|(i, o)| {
        let s = ((jump.v[i] - 0.5) / 1.5).clamp(0.0, 1.0);
        for c in 0..3 {
            o[c] = p.px[i][c] * s + dm.px[i][c] * (1.0 - s);
        }
    });
    out
}

// ------------------------------------------------------------------------------------------------ Hl

/// Highlight-safe: pass 1 keeps the brightest luma per pixel (beside the pyramid); pass 2 scores each highlight in
/// each slice and keeps the pixels of the best slice so far, so no slice is held.
pub(crate) struct Hl {
    w: usize,
    h: usize,
    thr: f32,
    rim: usize,
    blur: f32,
    mx: Vec<f32>,
    p: Option<Rgb>,
    lab: Vec<u32>,
    ncomp: usize,
    wgt: Vec<f32>,
    best: Vec<f64>,
    chosen: Vec<[f32; 3]>,
    seen: usize,
}

impl Hl {
    pub(crate) fn new(w: usize, h: usize, thr: f32, rim: usize, blur: f32) -> Self {
        Hl {
            w,
            h,
            thr,
            rim,
            blur,
            mx: vec![f32::MIN; w * h],
            p: None,
            lab: vec![],
            ncomp: 0,
            wgt: vec![],
            best: vec![],
            chosen: vec![],
            seen: 0,
        }
    }
    pub(crate) fn add(&mut self, f: &Rgb) {
        self.mx
            .par_iter_mut()
            .zip(f.px.par_iter())
            .for_each(|(m, p)| *m = m.max(0.25 * p[0] + 0.6 * p[1] + 0.15 * p[2]));
    }
    /// After pass 1, with the pyramid result. False: no highlights, finish() returns the pyramid.
    pub(crate) fn end_pass(&mut self, p: Rgb) -> bool {
        let (w, h, thr, rim) = (self.w, self.h, self.thr, self.rim);
        self.p = Some(p);
        let mut mx = std::mem::take(&mut self.mx);
        let top = {
            let mut c = mx.clone();
            let t = ops::percentile(&mut c, 99.7);
            if t == 0.0 { 1.0 } else { t }
        };
        let hi = ops::dilate(
            &Gray { w, h, v: mx.iter_mut().map(|v| if *v > thr * top { 1.0 } else { 0.0 }).collect() },
            rim,
        );
        drop(mx);
        let mask: Vec<u8> = hi.v.iter().map(|v| (*v > 0.0) as u8).collect();
        let (lab, sizes) = ops::components(&mask, w, h);
        if sizes.len() < 2 {
            return false;
        }
        self.wgt = ops::gaussian(&Gray { w, h, v: mask.iter().map(|m| *m as f32).collect() }, rim as f32 / 2.0).v;
        self.lab = lab;
        self.ncomp = sizes.len();
        self.best = vec![f64::MIN; sizes.len()];
        self.chosen = vec![[0.0; 3]; w * h];
        true
    }
    /// Pass 2: this slice's sharpness summed over each highlight; where it beats every earlier slice, take its pixels.
    pub(crate) fn pick(&mut self, f: &Rgb) {
        let e = sharpness(&luma(f), self.blur);
        self.pick_with(f, &e);
    }
    pub(crate) fn pick_many(&mut self, frames: &[Rgb]) {
        for chunk in frames.chunks(rayon::current_num_threads().max(1)) {
            let e: Vec<Gray> = chunk.par_iter().map(|f| sharpness(&luma(f), self.blur)).collect();
            for (f, e) in chunk.iter().zip(&e) {
                self.pick_with(f, e);
            }
        }
    }
    fn pick_with(&mut self, f: &Rgb, e: &Gray) {
        let mut score = vec![0f64; self.ncomp];
        for i in 0..self.w * self.h {
            let k = self.lab[i] as usize;
            if k > 0 {
                score[k] += e.v[i] as f64;
            }
        }
        // the first slice is the pick until a later one scores higher
        let first = self.seen == 0;
        self.seen += 1;
        let better: Vec<bool> = score
            .iter()
            .zip(self.best.iter_mut())
            .map(|(s, b)| {
                if *s > *b {
                    *b = *s;
                    true
                } else {
                    first
                }
            })
            .collect();
        let lab = &self.lab;
        self.chosen.par_iter_mut().enumerate().for_each(|(i, o)| {
            let k = lab[i] as usize;
            if k > 0 && better[k] {
                *o = f.px[i];
            }
        });
    }
    pub(crate) fn finish(mut self) -> Rgb {
        let p = self.p.take().expect("end_pass first");
        if self.ncomp < 2 {
            return p;
        }
        let mut out = p.clone();
        let (lab, wgt, chosen) = (&self.lab, &self.wgt, &self.chosen);
        out.px.par_iter_mut().enumerate().for_each(|(i, o)| {
            let k = lab[i] as usize;
            let wv = wgt[i];
            let one = if k > 0 { chosen[i] } else { p.px[i] };
            for c in 0..3 {
                o[c] = one[c] * wv + p.px[i][c] * (1.0 - wv);
            }
        });
        out
    }
}
