//! Streaming stacking: frames in one at a time, memory bounded by the output size.
use crate::fuse::{Dmap, Hl, Pmax, hybrid};
use crate::{AlignMode, Aligner, Method, Rgb};

/// Stacking options. `Default`: Pmax, 6 levels, power 1.5, sharpness blur 1.2, ECC alignment
/// on copies 1600 px wide (alignment is used by [`FocusStack`] only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Fusion method.
    pub method: Method,
    /// Pyramid levels (capped so the smallest level stays at least 16 px).
    pub levels: usize,
    /// Soft-select power: the weight of each slice is its local detail energy to this power (higher = harder select).
    pub power: f32,
    /// Gaussian sigma (px) applied before the Laplacian in the sharpness measure.
    pub blur: f32,
    /// Hl: a highlight is brighter than this fraction of the 99.7th percentile of the brightest luma.
    pub hl_threshold: f32,
    /// Hl: highlights grow by this many px (and blend over half of it).
    pub hl_rim: usize,
    /// How [`FocusStack`] aligns the frames.
    pub align: AlignMode,
    /// Alignment is fitted on copies at most this wide.
    pub align_width: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            method: Method::Pmax,
            levels: 6,
            power: 1.5,
            blur: 1.2,
            hl_threshold: 0.75,
            hl_rim: 6,
            align: AlignMode::Ecc,
            align_width: 1600,
        }
    }
}

/// Why a stacking call failed.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Width or height is zero.
    EmptySize,
    /// A frame's size differs from the size the stack was started with.
    FrameSize {
        /// The stack's size.
        expected: (usize, usize),
        /// The frame's size.
        got: (usize, usize),
    },
    /// finish() or end_pass() before any frame.
    NoFrames,
    /// The second pass saw a different number of frames than the first.
    FrameCount {
        /// Frames in the first pass.
        first_pass: usize,
        /// Frames in the second pass so far.
        second_pass: usize,
    },
    /// Frame `index` of the second pass is not the frame added at that place in the first pass.
    FrameChanged {
        /// The frame's place in the pass (0-based).
        index: usize,
    },
    /// A call out of order (a frame after the stack is done, finish() before the second pass, ...).
    Order(&'static str),
    /// A pixel buffer is too small for its size and stride.
    Buffer,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::EmptySize => write!(f, "width and height must be at least 1"),
            Error::FrameSize { expected, got } => {
                write!(f, "frame is {}x{}, the stack is {}x{}", got.0, got.1, expected.0, expected.1)
            }
            Error::NoFrames => write!(f, "no frames"),
            Error::FrameCount { first_pass, second_pass } => {
                write!(f, "second pass had {second_pass} frames, the first had {first_pass}")
            }
            Error::FrameChanged { index } => {
                write!(f, "frame {index} of the second pass is not the same as in the first")
            }
            Error::Order(s) => write!(f, "{s}"),
            Error::Buffer => write!(f, "pixel buffer too small for its size and stride"),
        }
    }
}
impl std::error::Error for Error {}

/// What to do after [`Stacker::end_pass`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Add the same frames again, in the same order, then call end_pass() again (Dmap, Hybrid, Hl with highlights).
    Again,
    /// Call finish().
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    First,
    Second,
    Done,
}

/// Streaming fusion of aligned slices (linear RGB), added one at a time in focus order.
///
/// Memory, per output pixel, whatever the number of frames (plus one frame's working set while it is added):
/// * Pmax: one pass, about 45 bytes (f32 pyramid sums, min / max for the halo clamp).
/// * Hl: Pmax plus 4 bytes; a second pass (with about 24 bytes) only when the frames have highlights.
/// * Dmap and Hybrid: two passes. The first keeps each slice's sharpness map (4 bytes per pixel per slice: the
///   per-pixel median needs every slice), so these grow with the frame count, at a third of keeping the frames.
///
/// Output is identical to the batch functions ([`stack`](crate::stack) etc.), which run this code.
pub struct Stacker {
    opts: Options,
    w: usize,
    h: usize,
    stage: Stage,
    n: usize,
    k: usize,
    sigs: Vec<u64>,
    first: Option<Rgb>,
    pmax: Option<Pmax>,
    dmap: Option<Dmap>,
    hl: Option<Hl>,
    p: Option<Rgb>,
    result: Option<Rgb>,
}

impl Stacker {
    /// A stacker for `w` x `h` frames.
    pub fn new(w: usize, h: usize, opts: Options) -> Result<Self, Error> {
        if w == 0 || h == 0 {
            return Err(Error::EmptySize);
        }
        let o = opts;
        let pm = || Some(Pmax::new(w, h, o.levels, o.power, o.blur));
        let (pmax, dmap, hl) = match o.method {
            Method::Pmax => (pm(), None, None),
            Method::Dmap => (None, Some(Dmap::new(w, h, o.blur)), None),
            Method::Hybrid => (pm(), Some(Dmap::new(w, h, o.blur)), None),
            Method::Hl => (pm(), None, Some(Hl::new(w, h, o.hl_threshold, o.hl_rim, o.blur))),
        };
        Ok(Stacker {
            opts,
            w,
            h,
            stage: Stage::First,
            n: 0,
            k: 0,
            sigs: vec![],
            first: None,
            pmax,
            dmap,
            hl,
            p: None,
            result: None,
        })
    }

    /// The options the stacker was made with.
    pub fn options(&self) -> &Options {
        &self.opts
    }
    /// Width and height.
    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }
    /// Frames added in the first pass.
    pub fn frames(&self) -> usize {
        self.n
    }

    /// Add the next frame (already aligned) of the current pass.
    pub fn add_frame(&mut self, f: &Rgb) -> Result<(), Error> {
        if (f.w, f.h) != (self.w, self.h) || f.px.len() != self.w * self.h {
            return Err(Error::FrameSize { expected: (self.w, self.h), got: (f.w, f.h) });
        }
        match self.stage {
            Stage::First => {
                self.sigs.push(signature(f));
                self.n += 1;
                // a single frame is the answer as it is (Pmax keeps its own copy)
                if self.pmax.is_none() {
                    self.first = if self.n == 1 { Some(f.clone()) } else { None };
                }
                if let Some(p) = &mut self.pmax {
                    p.add(f);
                }
                if let Some(d) = &mut self.dmap {
                    d.add(f);
                }
                if let Some(h) = &mut self.hl {
                    h.add(f);
                }
            }
            Stage::Second => {
                if self.k >= self.n {
                    return Err(Error::FrameCount { first_pass: self.n, second_pass: self.k + 1 });
                }
                if signature(f) != self.sigs[self.k] {
                    return Err(Error::FrameChanged { index: self.k });
                }
                if let Some(d) = &mut self.dmap {
                    d.compose(self.k, f);
                }
                if let Some(h) = &mut self.hl {
                    h.pick(f);
                }
                self.k += 1;
            }
            Stage::Done => return Err(Error::Order("the stack is complete: call finish()")),
        }
        Ok(())
    }

    /// Another frame follows (call before aligning it): frees the copy of the first frame kept in case it is the only
    /// one, so it is not held beside the next frame and its warp.
    pub fn more_coming(&mut self) {
        if self.stage == Stage::First && self.n >= 1 {
            self.first = None;
            if let Some(p) = &mut self.pmax {
                p.forget_first();
            }
        }
    }

    /// add_frame() for a frame the caller is done with, so it can be freed early (the lowest peak memory).
    pub fn push(&mut self, f: Rgb) -> Result<(), Error> {
        if self.stage != Stage::First || self.pmax.is_none() {
            return self.add_frame(&f);
        }
        if (f.w, f.h) != (self.w, self.h) || f.px.len() != self.w * self.h {
            return Err(Error::FrameSize { expected: (self.w, self.h), got: (f.w, f.h) });
        }
        self.sigs.push(signature(&f));
        self.n += 1;
        if let Some(d) = &mut self.dmap {
            d.add(&f);
        }
        if let Some(h) = &mut self.hl {
            h.add(&f);
        }
        self.pmax.as_mut().unwrap().add_owned(f);
        Ok(())
    }

    /// The next several frames at once: the same result as add_frame() on each in turn, with up to one frame per core
    /// in the works at a time (faster on small frames, more memory). The batch functions use it.
    pub fn add_frames(&mut self, frames: &[Rgb]) -> Result<(), Error> {
        if let Some(f) = frames.iter().find(|f| (f.w, f.h) != (self.w, self.h) || f.px.len() != self.w * self.h) {
            return Err(Error::FrameSize { expected: (self.w, self.h), got: (f.w, f.h) });
        }
        match self.stage {
            Stage::First => {
                self.sigs.extend(frames.iter().map(signature));
                let before = self.n;
                self.n += frames.len();
                if self.pmax.is_none() {
                    self.first = if before == 0 && frames.len() == 1 {
                        Some(frames[0].clone())
                    } else if self.n > 1 {
                        None
                    } else {
                        self.first.take()
                    };
                }
                if let Some(p) = &mut self.pmax {
                    p.add_many(frames);
                }
                if let Some(d) = &mut self.dmap {
                    d.add_many(frames);
                }
                if let Some(h) = &mut self.hl {
                    for f in frames {
                        h.add(f);
                    }
                }
            }
            Stage::Second => {
                if self.k + frames.len() > self.n {
                    return Err(Error::FrameCount { first_pass: self.n, second_pass: self.k + frames.len() });
                }
                for (j, f) in frames.iter().enumerate() {
                    if signature(f) != self.sigs[self.k + j] {
                        return Err(Error::FrameChanged { index: self.k + j });
                    }
                }
                if let Some(d) = &mut self.dmap {
                    for (j, f) in frames.iter().enumerate() {
                        d.compose(self.k + j, f);
                    }
                }
                if let Some(h) = &mut self.hl {
                    h.pick_many(frames);
                }
                self.k += frames.len();
            }
            Stage::Done => return Err(Error::Order("the stack is complete: call finish()")),
        }
        Ok(())
    }

    /// End of a pass over the frames: [`Pass::Again`] asks for the same frames again, in the same order.
    pub fn end_pass(&mut self) -> Result<Pass, Error> {
        match self.stage {
            Stage::First => {
                if self.n == 0 {
                    return Err(Error::NoFrames);
                }
                if self.n == 1 {
                    self.result = Some(match self.pmax.take() {
                        Some(p) => p.finish(),
                        None => self.first.take().unwrap(),
                    });
                    self.dmap = None;
                    self.hl = None;
                    self.stage = Stage::Done;
                    return Ok(Pass::Done);
                }
                let p = self.pmax.take().map(Pmax::finish);
                let again = match self.opts.method {
                    Method::Pmax => {
                        self.result = p;
                        false
                    }
                    Method::Dmap => {
                        self.dmap.as_mut().unwrap().end_pass();
                        true
                    }
                    Method::Hybrid => {
                        self.dmap.as_mut().unwrap().end_pass();
                        self.p = p;
                        true
                    }
                    Method::Hl => {
                        let h = self.hl.as_mut().unwrap();
                        let again = h.end_pass(p.unwrap());
                        if !again {
                            self.result = Some(self.hl.take().unwrap().finish());
                        }
                        again
                    }
                };
                self.stage = if again { Stage::Second } else { Stage::Done };
                Ok(if again { Pass::Again } else { Pass::Done })
            }
            Stage::Second => {
                if self.k != self.n {
                    return Err(Error::FrameCount { first_pass: self.n, second_pass: self.k });
                }
                self.result = Some(match self.opts.method {
                    Method::Dmap => self.dmap.take().unwrap().finish().0,
                    Method::Hybrid => {
                        let (dm, z, _) = self.dmap.take().unwrap().finish();
                        hybrid(self.p.as_ref().unwrap(), &dm, &z)
                    }
                    Method::Hl => self.hl.take().unwrap().finish(),
                    Method::Pmax => unreachable!(),
                });
                self.p = None;
                self.stage = Stage::Done;
                Ok(Pass::Done)
            }
            Stage::Done => Ok(Pass::Done),
        }
    }

    /// The stacked image. Ends the first pass itself when that is the only one (Pmax).
    pub fn finish(mut self) -> Result<Rgb, Error> {
        if self.stage == Stage::First && self.end_pass()? == Pass::Again {
            return Err(Error::Order("this method needs a second pass: add the frames again"));
        }
        if self.stage == Stage::Second {
            self.end_pass()?;
        }
        self.result.take().ok_or(Error::Order("no result"))
    }
}

/// Cheap fingerprint of a frame (a sparse sample of its pixels), to catch a second pass fed different frames.
fn signature(f: &Rgb) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let step = (f.px.len() / 4096).max(1);
    for p in f.px.iter().step_by(step) {
        for c in p {
            h = (h ^ c.to_bits() as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    h
}

/// Alignment + fusion, streaming: frames (linear RGB) in focus order, each aligned to the first as it arrives
/// (see [`Aligner`]) and fused at once; nothing but the stacker's sums and a small fitting copy is kept between frames.
/// For two-pass methods, add the same frames again after [`end_pass`](FocusStack::end_pass) says so (the second pass
/// reuses the first pass's warps).
pub struct FocusStack {
    aligner: Aligner,
    stacker: Stacker,
}

impl FocusStack {
    /// A stack for `w` x `h` frames.
    pub fn new(w: usize, h: usize, opts: Options) -> Result<Self, Error> {
        let stacker = Stacker::new(w, h, opts)?;
        Ok(FocusStack { aligner: Aligner::new(w, h, opts.align, opts.align_width), stacker })
    }
    /// The options the stack was made with.
    pub fn options(&self) -> &Options {
        self.stacker.options()
    }
    /// Width and height.
    pub fn size(&self) -> (usize, usize) {
        self.stacker.size()
    }
    /// The aligner, for the warps found so far ([`Aligner::transforms`]).
    pub fn aligner(&self) -> &Aligner {
        &self.aligner
    }

    /// Add the next frame (linear RGB) of the current pass: it is aligned, fused and dropped.
    pub fn add_frame(&mut self, f: Rgb) -> Result<(), Error> {
        let (w, h) = self.stacker.size();
        if (f.w, f.h) != (w, h) || f.px.len() != w * h {
            return Err(Error::FrameSize { expected: (w, h), got: (f.w, f.h) });
        }
        self.stacker.more_coming();
        let a = self.aligner.align(f);
        self.stacker.push(a)
    }

    /// An 8-bit frame (see [`Rgb::from_u8`]): `srgb` decodes the sRGB curve so the stack works in linear light.
    pub fn add_u8(&mut self, buf: &[u8], stride: usize, fmt: crate::PixelFormat, srgb: bool) -> Result<(), Error> {
        let (w, h) = self.stacker.size();
        if stride < w * fmt.bytes() || buf.len() < stride * (h - 1) + w * fmt.bytes() {
            return Err(Error::Buffer);
        }
        self.add_frame(Rgb::from_u8(buf, w, h, stride, fmt, srgb))
    }

    /// A 16-bit frame (see [`Rgb::from_u16`]; `stride` in samples, not bytes): `srgb` decodes the sRGB curve so the
    /// stack works in linear light. It costs no more memory than [`add_u8`](FocusStack::add_u8) beyond the caller's
    /// buffer: frames become linear floats either way. For 16-bit output, [`Rgb::to_u16`] the finished image.
    pub fn add_u16(&mut self, buf: &[u16], stride: usize, fmt: crate::PixelFormat16, srgb: bool) -> Result<(), Error> {
        let (w, h) = self.stacker.size();
        if stride < w * fmt.samples() || buf.len() < stride * (h - 1) + w * fmt.samples() {
            return Err(Error::Buffer);
        }
        self.add_frame(Rgb::from_u16(buf, w, h, stride, fmt, srgb))
    }

    /// End of a pass over the frames: [`Pass::Again`] asks for the same frames again, in the same order.
    pub fn end_pass(&mut self) -> Result<Pass, Error> {
        let p = self.stacker.end_pass()?;
        if p == Pass::Again {
            self.aligner.rewind();
        }
        Ok(p)
    }

    /// The stacked image, linear RGB. Ends the first pass itself when that is the only one (Pmax).
    pub fn finish(self) -> Result<Rgb, Error> {
        self.stacker.finish()
    }
}
