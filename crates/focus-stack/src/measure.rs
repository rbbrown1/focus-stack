//! Focus measures: luma, the per-pixel sharpness and per-tile best slice.
use crate::{Gray, Rgb, ops};
use rayon::prelude::*;

/// Luma of a linear RGB image: 0.25 R + 0.6 G + 0.15 B.
pub fn luma(img: &Rgb) -> Gray {
    Gray { w: img.w, h: img.h, v: img.px.par_iter().map(|p| 0.25 * p[0] + 0.6 * p[1] + 0.15 * p[2]).collect() }
}

/// Squared Laplacian of the blurred luma: the per-pixel focus measure.
pub fn sharpness(g: &Gray, blur: f32) -> Gray {
    let l = ops::laplacian3(&ops::gaussian(g, blur));
    Gray { w: g.w, h: g.h, v: l.v.par_iter().map(|x| x * x).collect() }
}

/// Per-tile best slice (fractional, parabola fit) for a stack of luma images: (depth, ok) per tile, row-major tiles.
/// A tile is ok when its peak is over twice its median and above half the 60th percentile of all peaks.
pub fn depth_tiles(stack: &[Gray], tile: usize) -> (usize, usize, Vec<f32>, Vec<bool>) {
    let (tw, th) = (stack[0].w / tile, stack[0].h / tile);
    let e: Vec<Vec<f32>> = stack
        .par_iter()
        .map(|g| {
            let s = sharpness(g, 1.2);
            let r = ops::resize(&Rgb { w: s.w, h: s.h, px: s.v.iter().map(|v| [*v; 3]).collect() }, tw, th);
            r.px.iter().map(|p| p[0]).collect()
        })
        .collect();
    let n = stack.len();
    let mut z = vec![0f32; tw * th];
    let mut pk = vec![0f32; tw * th];
    let mut conf = vec![0f32; tw * th];
    for i in 0..tw * th {
        let col: Vec<f32> = e.iter().map(|v| v[i]).collect();
        let (k, p) = col.iter().enumerate().fold((0, f32::MIN), |a, (k, v)| if *v > a.1 { (k, *v) } else { a });
        let med = ops::percentile(&mut col.clone(), 50.0);
        let kk = k.clamp(1, n.saturating_sub(2).max(1));
        let (a, b, c) = (col[kk.saturating_sub(1)], col[kk], col[(kk + 1).min(n - 1)]);
        let den = a - 2.0 * b + c;
        let off = if den.abs() > 1e-12 { 0.5 * (a - c) / den } else { 0.0 };
        z[i] = kk as f32 + off.clamp(-1.0, 1.0);
        pk[i] = p;
        conf[i] = p / (med + 1e-9);
    }
    let thr = (ops::percentile(&mut pk.clone(), 60.0) * 0.5).max(1e-7);
    let ok = (0..tw * th).map(|i| pk[i] > thr && conf[i] > 2.0).collect();
    (tw, th, z, ok)
}
