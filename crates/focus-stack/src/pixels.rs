//! 8- and 16-bit pixel buffers to and from linear [`Rgb`].
use crate::Rgb;
use rayon::prelude::*;
use std::sync::OnceLock;

/// Byte order of a 4-byte (or 3-byte) pixel. Alpha is ignored on input and written as 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// R, G, B, A.
    Rgba8,
    /// B, G, R, A.
    Bgra8,
    /// R, G, B.
    Rgb8,
}

impl PixelFormat {
    /// Bytes per pixel.
    pub fn bytes(self) -> usize {
        if self == PixelFormat::Rgb8 { 3 } else { 4 }
    }
    fn order(self) -> [usize; 3] {
        if self == PixelFormat::Bgra8 { [2, 1, 0] } else { [0, 1, 2] }
    }
}

/// Channel order of a 16-bit pixel: 4 (or 3) `u16` samples. Alpha is ignored on input and written as 65535.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat16 {
    /// R, G, B, A.
    Rgba16,
    /// R, G, B.
    Rgb16,
}

impl PixelFormat16 {
    /// `u16` samples per pixel.
    pub fn samples(self) -> usize {
        if self == PixelFormat16::Rgb16 { 3 } else { 4 }
    }
    /// Bytes per pixel.
    pub fn bytes(self) -> usize {
        2 * self.samples()
    }
}

/// sRGB transfer curve, decode (0..1 encoded -> 0..1 linear).
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}
/// sRGB transfer curve, encode (0..1 linear -> 0..1 encoded), clamped to 0..1.
pub fn linear_to_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

fn lut() -> &'static [f32; 256] {
    static L: OnceLock<[f32; 256]> = OnceLock::new();
    L.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)))
}

/// Every 16-bit level sRGB-decoded (256 KB, made on first use).
fn lut16() -> &'static [f32] {
    static L: OnceLock<Vec<f32>> = OnceLock::new();
    L.get_or_init(|| (0..65536u32).into_par_iter().map(|i| srgb_to_linear(i as f32 / 65535.0)).collect())
}

impl Rgb {
    /// An 8-bit buffer (rows `stride` bytes apart) as linear RGB: sRGB-decoded when `srgb`, else scaled to 0..1.
    pub fn from_u8(buf: &[u8], w: usize, h: usize, stride: usize, fmt: PixelFormat, srgb: bool) -> Rgb {
        let (b, o) = (fmt.bytes(), fmt.order());
        assert!(stride >= w * b && buf.len() >= stride * (h.max(1) - 1) + w * b, "buffer too small");
        let l = lut();
        let mut img = Rgb::new(w, h);
        img.px.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
            let src = &buf[y * stride..y * stride + w * b];
            for (p, s) in row.iter_mut().zip(src.chunks_exact(b)) {
                *p = if srgb {
                    [l[s[o[0]] as usize], l[s[o[1]] as usize], l[s[o[2]] as usize]]
                } else {
                    [s[o[0]] as f32 / 255.0, s[o[1]] as f32 / 255.0, s[o[2]] as f32 / 255.0]
                };
            }
        });
        img
    }

    /// Write into an 8-bit buffer (rows `stride` bytes apart): sRGB-encoded when `srgb`, rounded, clamped; alpha 255.
    pub fn to_u8(&self, buf: &mut [u8], stride: usize, fmt: PixelFormat, srgb: bool) {
        let (b, o, w) = (fmt.bytes(), fmt.order(), self.w);
        assert!(stride >= w * b && buf.len() >= stride * (self.h.max(1) - 1) + w * b, "buffer too small");
        buf.par_chunks_mut(stride).take(self.h).enumerate().for_each(|(y, row)| {
            for (d, p) in row[..w * b].chunks_exact_mut(b).zip(&self.px[y * w..(y + 1) * w]) {
                for c in 0..3 {
                    let v = if srgb { linear_to_srgb(p[c]) } else { p[c].clamp(0.0, 1.0) };
                    d[o[c]] = (v * 255.0 + 0.5) as u8;
                }
                if b == 4 {
                    d[3] = 255;
                }
            }
        });
    }

    /// A 16-bit buffer (rows `stride` samples apart, not bytes) as linear RGB: sRGB-decoded when `srgb`, else scaled
    /// to 0..1.
    pub fn from_u16(buf: &[u16], w: usize, h: usize, stride: usize, fmt: PixelFormat16, srgb: bool) -> Rgb {
        let b = fmt.samples();
        assert!(stride >= w * b && buf.len() >= stride * (h.max(1) - 1) + w * b, "buffer too small");
        let l = if srgb { Some(lut16()) } else { None };
        let mut img = Rgb::new(w, h);
        img.px.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
            let src = &buf[y * stride..y * stride + w * b];
            for (p, s) in row.iter_mut().zip(src.chunks_exact(b)) {
                *p = match l {
                    Some(l) => [l[s[0] as usize], l[s[1] as usize], l[s[2] as usize]],
                    None => [s[0] as f32 / 65535.0, s[1] as f32 / 65535.0, s[2] as f32 / 65535.0],
                };
            }
        });
        img
    }

    /// Write into a 16-bit buffer (rows `stride` samples apart, not bytes): sRGB-encoded when `srgb`, rounded,
    /// clamped; alpha 65535.
    pub fn to_u16(&self, buf: &mut [u16], stride: usize, fmt: PixelFormat16, srgb: bool) {
        let (b, w) = (fmt.samples(), self.w);
        assert!(stride >= w * b && buf.len() >= stride * (self.h.max(1) - 1) + w * b, "buffer too small");
        buf.par_chunks_mut(stride).take(self.h).enumerate().for_each(|(y, row)| {
            for (d, p) in row[..w * b].chunks_exact_mut(b).zip(&self.px[y * w..(y + 1) * w]) {
                for c in 0..3 {
                    let v = if srgb { linear_to_srgb(p[c]) } else { p[c].clamp(0.0, 1.0) };
                    d[c] = (v * 65535.0 + 0.5) as u16;
                }
                if b == 4 {
                    d[3] = u16::MAX;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_every_level() {
        let buf: Vec<u8> = (0..256u32).flat_map(|v| [v as u8, (255 - v) as u8, (v / 2) as u8, 7]).collect();
        let img = Rgb::from_u8(&buf, 256, 1, 1024, PixelFormat::Bgra8, true);
        let mut out = vec![0u8; 1024];
        img.to_u8(&mut out, 1024, PixelFormat::Bgra8, true);
        for (a, b) in buf.chunks(4).zip(out.chunks(4)) {
            assert_eq!(&a[..3], &b[..3]);
            assert_eq!(b[3], 255);
        }
        assert_eq!(img.px[255][2], 1.0); // B of BGRA is the third channel
    }

    #[test]
    fn round_trip_every_16_bit_level() {
        for srgb in [true, false] {
            let buf: Vec<u16> = (0..65536u32).flat_map(|v| [v as u16, (65535 - v) as u16, (v / 3) as u16, 7]).collect();
            let img = Rgb::from_u16(&buf, 65536, 1, 65536 * 4, PixelFormat16::Rgba16, srgb);
            let mut out = vec![0u16; 65536 * 4];
            img.to_u16(&mut out, 65536 * 4, PixelFormat16::Rgba16, srgb);
            let worst = buf.iter().zip(&out).enumerate().filter(|(i, _)| i % 4 != 3);
            let worst = worst.map(|(_, (a, b))| (*a as i32 - *b as i32).abs()).max().unwrap();
            assert!(worst <= 1, "srgb {srgb}: off by {worst}");
            assert!(out.chunks(4).all(|p| p[3] == 65535));
            assert_eq!((img.px[0][0], img.px[65535][0]), (0.0, 1.0));
        }
        // Rgb16, rows padded to 4 samples
        let buf: Vec<u16> = vec![1000, 2000, 3000, 9, 4000, 5000, 60000, 9];
        let img = Rgb::from_u16(&buf, 1, 2, 4, PixelFormat16::Rgb16, true);
        let mut out = vec![0u16; 8];
        img.to_u16(&mut out, 4, PixelFormat16::Rgb16, true);
        assert_eq!(out, [1000, 2000, 3000, 0, 4000, 5000, 60000, 0]);
    }

    /// An 8-bit level widened to 16 bits (x 257) decodes to the same linear value.
    #[test]
    fn widened_8_bit_is_the_same_light() {
        for v in 0..256u32 {
            let a = Rgb::from_u8(&[v as u8; 3], 1, 1, 3, PixelFormat::Rgb8, true).px[0][0];
            let b = Rgb::from_u16(&[(v * 257) as u16; 3], 1, 1, 3, PixelFormat16::Rgb16, true).px[0][0];
            assert!((a - b).abs() <= 1e-6 * a.max(1e-3), "{v}: {a} {b}");
        }
    }
}
