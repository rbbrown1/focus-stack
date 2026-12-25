//! C ABI over [`focus_stack::FocusStack`] (header: include/focus_stack.h). Panics never cross the boundary: each call
//! catches them and returns FS_ERR_INTERNAL.
#![warn(missing_docs)]
#![allow(clippy::missing_safety_doc)]
use focus_stack::{AlignMode, Error, FocusStack, Method, Options, Pass, PixelFormat, PixelFormat16};
use std::ffi::{CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Success.
pub const FS_OK: i32 = 0;
/// From [`fs_end_pass`]: add the same frames again, in the same order.
pub const FS_AGAIN: i32 = 1;
/// A null pointer, an unknown format, a buffer too small, or an odd 16-bit address or stride.
pub const FS_ERR_ARGUMENT: i32 = -1;
/// The frame's size differs from [`fs_begin`]'s.
pub const FS_ERR_SIZE: i32 = -2;
/// A call out of order: no frames, finish before the second pass, a call after finish.
pub const FS_ERR_ORDER: i32 = -3;
/// The second pass had a different number of frames, or a different frame.
pub const FS_ERR_FRAMES: i32 = -4;
/// A bug: the text is in [`fs_last_error`].
pub const FS_ERR_INTERNAL: i32 = -5;

/// 8 bit R, G, B, A.
pub const FS_PIXEL_RGBA8: u32 = 0;
/// 8 bit B, G, R, A.
pub const FS_PIXEL_BGRA8: u32 = 1;
/// 8 bit R, G, B.
pub const FS_PIXEL_RGB8: u32 = 2;
/// 16 bit R, G, B, A: native-endian `u16` samples; the buffer 2-byte aligned, the stride in bytes and even.
pub const FS_PIXEL_RGBA16: u32 = 3;
/// 16 bit R, G, B, as [`FS_PIXEL_RGBA16`].
pub const FS_PIXEL_RGB16: u32 = 4;

/// Stacking options (`FSOptions` in the header). [`fs_options_default`] fills in the defaults.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FSOptions {
    /// 0 pmax, 1 dmap, 2 hybrid, 3 hl.
    pub method: u32,
    /// Pyramid levels.
    pub levels: u32,
    /// Soft-select power.
    pub power: f32,
    /// Sharpness blur sigma, px.
    pub blur: f32,
    /// Hl: a highlight is brighter than this fraction of the 99.7th percentile.
    pub hl_threshold: f32,
    /// Hl: highlights grow by this many px.
    pub hl_rim: u32,
    /// 0 none, 1 shift, 2 ECC.
    pub align: u32,
    /// Fit the alignment on copies this wide.
    pub align_width: u32,
    /// 1: pixels are sRGB, stacked in linear light; 0: used as they are.
    pub srgb: u32,
}

/// A stack in progress (opaque in C).
pub struct FSStack {
    st: Option<FocusStack>,
    w: usize,
    h: usize,
    srgb: bool,
    err: CString,
}

fn defaults() -> FSOptions {
    let o = Options::default();
    FSOptions {
        method: 0,
        levels: o.levels as u32,
        power: o.power,
        blur: o.blur,
        hl_threshold: o.hl_threshold,
        hl_rim: o.hl_rim as u32,
        align: 2,
        align_width: o.align_width as u32,
        srgb: 1,
    }
}

fn options(o: &FSOptions) -> Option<Options> {
    let method = match o.method {
        0 => Method::Pmax,
        1 => Method::Dmap,
        2 => Method::Hybrid,
        3 => Method::Hl,
        _ => return None,
    };
    let align = match o.align {
        0 => AlignMode::None,
        1 => AlignMode::Shift,
        2 => AlignMode::Ecc,
        _ => return None,
    };
    let pos = |x: f32| x > 0.0 && x.is_finite();
    if o.levels == 0 || !pos(o.power) || !pos(o.blur) || !pos(o.hl_threshold) || o.srgb > 1 {
        return None;
    }
    Some(Options {
        method,
        levels: o.levels as usize,
        power: o.power,
        blur: o.blur,
        hl_threshold: o.hl_threshold,
        hl_rim: o.hl_rim as usize,
        align,
        align_width: o.align_width.max(16) as usize,
    })
}

#[derive(Clone, Copy)]
enum Format {
    U8(PixelFormat),
    U16(PixelFormat16),
}

impl Format {
    fn bytes(self) -> usize {
        match self {
            Format::U8(f) => f.bytes(),
            Format::U16(f) => f.bytes(),
        }
    }
}

fn format(f: u32) -> Option<Format> {
    match f {
        FS_PIXEL_RGBA8 => Some(Format::U8(PixelFormat::Rgba8)),
        FS_PIXEL_BGRA8 => Some(Format::U8(PixelFormat::Bgra8)),
        FS_PIXEL_RGB8 => Some(Format::U8(PixelFormat::Rgb8)),
        FS_PIXEL_RGBA16 => Some(Format::U16(PixelFormat16::Rgba16)),
        FS_PIXEL_RGB16 => Some(Format::U16(PixelFormat16::Rgb16)),
        _ => None,
    }
}

/// A buffer's checks: not null, rows at least a pixel row long, and for 16-bit formats `u16`-aligned with an even stride.
fn check(p: *const u8, stride: usize, w: usize, fmt: Format, what: &str) -> Result<(), (i32, String)> {
    if p.is_null() || stride < w * fmt.bytes() {
        return Err((FS_ERR_ARGUMENT, format!("null {what} or stride below width x bytes per pixel")));
    }
    if matches!(fmt, Format::U16(_)) && (p as usize | stride) & 1 != 0 {
        return Err((FS_ERR_ARGUMENT, format!("16-bit {what}: the address and the stride must be even")));
    }
    Ok(())
}

fn code(e: &Error) -> i32 {
    match e {
        Error::EmptySize | Error::FrameSize { .. } => FS_ERR_SIZE,
        Error::NoFrames | Error::Order(_) => FS_ERR_ORDER,
        Error::FrameCount { .. } | Error::FrameChanged { .. } => FS_ERR_FRAMES,
        Error::Buffer => FS_ERR_ARGUMENT,
    }
}

impl FSStack {
    fn fail(&mut self, c: i32, msg: String) -> i32 {
        self.err = CString::new(msg.replace('\0', " ")).unwrap_or_default();
        c
    }
    /// Run `f`, turning errors and panics into a return code and fs_last_error's text.
    fn guard(&mut self, f: impl FnOnce(&mut FSStack) -> Result<i32, (i32, String)>) -> i32 {
        self.err = CString::default();
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(Ok(c)) => c,
            Ok(Err((c, m))) => self.fail(c, m),
            Err(p) => {
                let m = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                self.st = None;
                self.fail(FS_ERR_INTERNAL, format!("internal error: {m}"))
            }
        }
    }
}

fn err(e: Error) -> (i32, String) {
    (code(&e), e.to_string())
}

/// Fill `options` with the defaults.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_options_default(options: *mut FSOptions) {
    if !options.is_null() {
        unsafe { *options = defaults() }
    }
}

/// `size_of::<FSOptions>()`, for checking the header against the library.
#[unsafe(no_mangle)]
pub extern "C" fn fs_options_size() -> usize {
    std::mem::size_of::<FSOptions>()
}

/// The library version, a static NUL-terminated string.
#[unsafe(no_mangle)]
pub extern "C" fn fs_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr() as *const c_char
}

/// Start a stack of `width` x `height` frames; null if a size is 0 or an option is out of range. `options` may be null
/// (the defaults).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_begin(width: u32, height: u32, options: *const FSOptions) -> *mut FSStack {
    let o = if options.is_null() { defaults() } else { unsafe { *options } };
    let r = catch_unwind(|| {
        let opts = self::options(&o)?;
        let st = FocusStack::new(width as usize, height as usize, opts).ok()?;
        Some(Box::into_raw(Box::new(FSStack {
            st: Some(st),
            w: width as usize,
            h: height as usize,
            srgb: o.srgb == 1,
            err: CString::default(),
        })))
    });
    r.ok().flatten().unwrap_or(std::ptr::null_mut())
}

/// Add the next frame of the current pass; `stride` is in bytes for every format.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_add_frame(stack: *mut FSStack, pixels: *const u8, stride: usize, format: u32) -> i32 {
    let Some(s) = (unsafe { stack.as_mut() }) else { return FS_ERR_ARGUMENT };
    s.guard(|s| {
        let fmt = self::format(format).ok_or((FS_ERR_ARGUMENT, format!("unknown pixel format {format}")))?;
        check(pixels, stride, s.w, fmt, "pixels")?;
        let len = stride * (s.h - 1) + s.w * fmt.bytes();
        let srgb = s.srgb;
        let st = s.st.as_mut().ok_or((FS_ERR_ORDER, "the stack is finished".to_string()))?;
        match fmt {
            Format::U8(f) => {
                let buf = unsafe { std::slice::from_raw_parts(pixels, len) };
                st.add_u8(buf, stride, f, srgb).map_err(err)?;
            }
            Format::U16(f) => {
                let buf = unsafe { std::slice::from_raw_parts(pixels as *const u16, len / 2) };
                st.add_u16(buf, stride / 2, f, srgb).map_err(err)?;
            }
        }
        Ok(FS_OK)
    })
}

/// End a pass: [`FS_AGAIN`] (add the same frames again) or [`FS_OK`], or an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_end_pass(stack: *mut FSStack) -> i32 {
    let Some(s) = (unsafe { stack.as_mut() }) else { return FS_ERR_ARGUMENT };
    s.guard(|s| {
        let st = s.st.as_mut().ok_or((FS_ERR_ORDER, "the stack is finished".to_string()))?;
        Ok(match st.end_pass().map_err(err)? {
            Pass::Again => FS_AGAIN,
            Pass::Done => FS_OK,
        })
    })
}

/// Write the stacked image (`width` x `height` pixels) to `out`. Afterwards only [`fs_free`] is valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_finish(stack: *mut FSStack, out: *mut u8, stride: usize, format: u32) -> i32 {
    let Some(s) = (unsafe { stack.as_mut() }) else { return FS_ERR_ARGUMENT };
    s.guard(|s| {
        let fmt = self::format(format).ok_or((FS_ERR_ARGUMENT, format!("unknown pixel format {format}")))?;
        check(out, stride, s.w, fmt, "output")?;
        let st = s.st.take().ok_or((FS_ERR_ORDER, "the stack is finished".to_string()))?;
        let img = st.finish().map_err(err)?;
        let len = stride * (s.h - 1) + s.w * fmt.bytes();
        match fmt {
            Format::U8(f) => img.to_u8(unsafe { std::slice::from_raw_parts_mut(out, len) }, stride, f, s.srgb),
            Format::U16(f) => {
                let buf = unsafe { std::slice::from_raw_parts_mut(out as *mut u16, len / 2) };
                img.to_u16(buf, stride / 2, f, s.srgb)
            }
        }
        Ok(FS_OK)
    })
}

/// The last error on this stack, or "" (valid until the next call on it).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_last_error(stack: *const FSStack) -> *const c_char {
    match unsafe { stack.as_ref() } {
        Some(s) => s.err.as_ptr(),
        None => c"".as_ptr(),
    }
}

/// Free a stack (null is ignored).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fs_free(stack: *mut FSStack) {
    if !stack.is_null() {
        drop(unsafe { Box::from_raw(stack) });
    }
}
