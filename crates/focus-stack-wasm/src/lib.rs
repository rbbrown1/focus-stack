//! focus-stack for WebAssembly: the streaming [`FocusStack`] (alignment + fusion) behind a small wasm-bindgen API.
//!
//! ```js
//! import init, { Stack, StackOptions } from "./pkg/focus_stack_wasm.js";
//! await init();
//! const o = new StackOptions(); o.method = "pmax";            // pmax | hybrid | dmap | hl; o.align = ecc | shift | none
//! const st = new Stack(width, height, o);
//! do { for (const rgba of frames) st.addRgba(rgba); } while (st.endPass());   // true: add the same frames again
//! const out = st.finish();                                     // Uint8Array, RGBA 8-bit sRGB, width x height
//! ```
//! The threads build also exports `initThreadPool(n)` (wasm-bindgen-rayon); call it once after `init()`.
#![warn(missing_docs)]
use focus_stack::{AlignMode, FocusStack, Method, Options, Pass, PixelFormat};
use wasm_bindgen::prelude::*;

pub mod scene;
pub mod synth;

#[cfg(all(target_arch = "wasm32", feature = "threads"))]
pub use wasm_bindgen_rayon::init_thread_pool;

/// Threads in the pool (1 without the threads build).
#[wasm_bindgen]
pub fn threads() -> usize {
    rayon::current_num_threads()
}

/// Which build this is: "threads", "simd" or "plain".
#[wasm_bindgen]
pub fn build() -> String {
    if cfg!(feature = "threads") {
        "threads".into()
    } else if cfg!(target_feature = "simd128") {
        "simd".into()
    } else {
        "plain".into()
    }
}

/// Bytes of wasm linear memory now (it only grows, so this is also the peak). 0 outside wasm.
#[wasm_bindgen(js_name = memoryBytes)]
pub fn memory_bytes() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        (core::arch::wasm32::memory_size(0) * 65536) as f64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0.0
    }
}

/// Stacking options. Defaults: pmax, ECC alignment on copies 1600 px wide, 6 levels, power 1.5.
#[wasm_bindgen]
#[derive(Clone, Copy, Debug)]
pub struct StackOptions {
    o: Options,
}

#[wasm_bindgen]
impl StackOptions {
    /// The defaults.
    #[wasm_bindgen(constructor)]
    pub fn new() -> StackOptions {
        StackOptions { o: Options::default() }
    }

    /// Fusion method: "pmax", "dmap", "hybrid" or "hl".
    #[wasm_bindgen(getter)]
    pub fn method(&self) -> String {
        method_name(self.o.method).into()
    }
    /// Set the fusion method by name.
    #[wasm_bindgen(setter)]
    pub fn set_method(&mut self, m: &str) -> Result<(), JsError> {
        self.o.method = parse_method(m).map_err(|e| JsError::new(&e))?;
        Ok(())
    }
    /// Alignment: "ecc", "shift" or "none".
    #[wasm_bindgen(getter)]
    pub fn align(&self) -> String {
        match self.o.align {
            AlignMode::Ecc => "ecc",
            AlignMode::Shift => "shift",
            AlignMode::None => "none",
        }
        .into()
    }
    /// Set the alignment by name.
    #[wasm_bindgen(setter)]
    pub fn set_align(&mut self, a: &str) -> Result<(), JsError> {
        self.o.align = parse_align(a).map_err(|e| JsError::new(&e))?;
        Ok(())
    }
    /// Pyramid levels.
    #[wasm_bindgen(getter)]
    pub fn levels(&self) -> u32 {
        self.o.levels as u32
    }
    /// Set the pyramid levels (1 at least).
    #[wasm_bindgen(setter)]
    pub fn set_levels(&mut self, v: u32) {
        self.o.levels = v.max(1) as usize;
    }
    /// Soft-select power of pmax.
    #[wasm_bindgen(getter)]
    pub fn power(&self) -> f32 {
        self.o.power
    }
    /// Set the soft-select power.
    #[wasm_bindgen(setter)]
    pub fn set_power(&mut self, v: f32) {
        self.o.power = v;
    }
    /// Sharpness blur sigma, px.
    #[wasm_bindgen(getter)]
    pub fn blur(&self) -> f32 {
        self.o.blur
    }
    /// Set the sharpness blur sigma.
    #[wasm_bindgen(setter)]
    pub fn set_blur(&mut self, v: f32) {
        self.o.blur = v;
    }
    /// The alignment is fitted on copies at most this wide.
    #[wasm_bindgen(getter, js_name = alignWidth)]
    pub fn align_width(&self) -> u32 {
        self.o.align_width as u32
    }
    /// Set the fitting width (64 at least).
    #[wasm_bindgen(setter, js_name = alignWidth)]
    pub fn set_align_width(&mut self, v: u32) {
        self.o.align_width = v.max(64) as usize;
    }
}

impl Default for StackOptions {
    fn default() -> Self {
        Self::new()
    }
}

/// A method by name ("pmax", "dmap", "hybrid", "hl"; "" is pmax).
pub fn parse_method(m: &str) -> Result<Method, String> {
    Ok(match m.to_ascii_lowercase().as_str() {
        "pmax" | "" => Method::Pmax,
        "dmap" => Method::Dmap,
        "hybrid" => Method::Hybrid,
        "hl" => Method::Hl,
        _ => return Err(format!("unknown method {m:?}: pmax, hybrid, dmap or hl")),
    })
}
fn method_name(m: Method) -> &'static str {
    match m {
        Method::Pmax => "pmax",
        Method::Dmap => "dmap",
        Method::Hybrid => "hybrid",
        Method::Hl => "hl",
    }
}
/// An alignment by name ("ecc", "shift", "none"; "" is ecc).
pub fn parse_align(a: &str) -> Result<AlignMode, String> {
    Ok(match a.to_ascii_lowercase().as_str() {
        "ecc" | "" => AlignMode::Ecc,
        "shift" => AlignMode::Shift,
        "none" => AlignMode::None,
        _ => return Err(format!("unknown alignment {a:?}: ecc, shift or none")),
    })
}

/// Streaming stack: frames (in focus order) in one at a time; memory stays at the stack's own sums plus one frame.
#[wasm_bindgen]
pub struct Stack {
    st: Option<FocusStack>,
    w: usize,
    h: usize,
    again: bool,
}

#[wasm_bindgen]
impl Stack {
    /// A stack for `width` x `height` frames (`options` may be left out for the defaults).
    #[wasm_bindgen(constructor)]
    pub fn new(width: u32, height: u32, options: Option<StackOptions>) -> Result<Stack, JsError> {
        let o = options.unwrap_or_default().o;
        let st = FocusStack::new(width as usize, height as usize, o).map_err(|e| JsError::new(&e.to_string()))?;
        Ok(Stack { st: Some(st), w: width as usize, h: height as usize, again: false })
    }

    /// Frame width.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.w as u32
    }
    /// Frame height.
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.h as u32
    }

    fn inner(&mut self) -> Result<&mut FocusStack, JsError> {
        self.st.as_mut().ok_or_else(|| JsError::new("the stack is finished"))
    }

    /// One frame, RGBA (or RGBX) 8-bit sRGB, `width * 4` bytes a row, as from `ImageData.data`.
    #[wasm_bindgen(js_name = addRgba)]
    pub fn add_rgba(&mut self, rgba: &[u8]) -> Result<(), JsError> {
        let w = self.w;
        self.inner()?.add_u8(rgba, w * 4, PixelFormat::Rgba8, true).map_err(|e| JsError::new(&e.to_string()))
    }

    /// One frame as a JPEG or PNG file's bytes (the decode feature).
    #[cfg(feature = "decode")]
    #[wasm_bindgen(js_name = addEncoded)]
    pub fn add_encoded(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        let img = decode(bytes)?;
        if (img.w, img.h) != (self.w, self.h) {
            return Err(JsError::new(&format!("frame is {}x{}, the stack is {}x{}", img.w, img.h, self.w, self.h)));
        }
        self.add_rgba(&img.rgba)
    }

    /// End of a pass over the frames. `true`: add the same frames again, in the same order, then call it again
    /// (dmap, hybrid, and hl when the frames have highlights). `false`: call finish().
    #[wasm_bindgen(js_name = endPass)]
    pub fn end_pass(&mut self) -> Result<bool, JsError> {
        self.again = self.inner()?.end_pass().map_err(|e| JsError::new(&e.to_string()))? == Pass::Again;
        Ok(self.again)
    }

    /// The stacked image, RGBA 8-bit sRGB (alpha 255), `width * height * 4` bytes. Frees the stack.
    pub fn finish(&mut self) -> Result<Vec<u8>, JsError> {
        let st = self.st.take().ok_or_else(|| JsError::new("the stack is finished"))?;
        let img = st.finish().map_err(|e| JsError::new(&e.to_string()))?;
        let mut out = vec![0u8; img.w * img.h * 4];
        img.to_u8(&mut out, img.w * 4, PixelFormat::Rgba8, true);
        Ok(out)
    }
}

/// A decoded image: RGBA 8-bit.
#[wasm_bindgen]
pub struct Image {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl Image {
    /// Width.
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.w as u32
    }
    /// Height.
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.h as u32
    }
    /// The pixels (moves them out: a second call returns an empty array).
    #[wasm_bindgen(js_name = takeRgba)]
    pub fn take_rgba(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.rgba)
    }
}

/// Decode a JPEG or PNG (EXIF orientation applied) to RGBA 8-bit.
#[cfg(feature = "decode")]
#[wasm_bindgen]
pub fn decode(bytes: &[u8]) -> Result<Image, JsError> {
    use image::{DynamicImage, ImageDecoder, ImageReader};
    let e = |x: image::ImageError| JsError::new(&x.to_string());
    let mut dec = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|x| JsError::new(&x.to_string()))?
        .into_decoder()
        .map_err(e)?;
    let orient = dec.orientation().map_err(e)?;
    let mut img = DynamicImage::from_decoder(dec).map_err(e)?;
    img.apply_orientation(orient);
    let (w, h) = (img.width() as usize, img.height() as usize);
    Ok(Image { w, h, rgba: img.into_rgba8().into_raw() })
}

/// Stack whole frames already in memory (RGBA 8-bit sRGB, all `width` x `height`): both passes when the method
/// needs them. Returns RGBA 8-bit sRGB.
pub fn stack_rgba(frames: &[&[u8]], width: usize, height: usize, opts: Options) -> Result<Vec<u8>, String> {
    let mut st = FocusStack::new(width, height, opts).map_err(|e| e.to_string())?;
    loop {
        for f in frames {
            st.add_u8(f, width * 4, PixelFormat::Rgba8, true).map_err(|e| e.to_string())?;
        }
        if st.end_pass().map_err(|e| e.to_string())? == Pass::Done {
            break;
        }
    }
    let img = st.finish().map_err(|e| e.to_string())?;
    let mut out = vec![0u8; width * height * 4];
    img.to_u8(&mut out, width * 4, PixelFormat::Rgba8, true);
    Ok(out)
}

/// Slice `k` of a synthetic `n`-slice focus bracket, `width` x `height`, RGBA 8-bit sRGB (for tests and speed runs).
#[wasm_bindgen(js_name = synthFrame)]
pub fn synth_frame(width: u32, height: u32, k: u32, n: u32) -> Vec<u8> {
    synth::frame(width as usize, height as usize, k as usize, n as usize)
}

/// The demo's sample bracket: synthetic marbles on tilted graph paper (see `scene.rs`), made on the device.
#[wasm_bindgen]
pub struct Sample {
    s: scene::Scene,
    w: usize,
}

#[wasm_bindgen]
impl Sample {
    /// The scene at `width` x `height`.
    #[wasm_bindgen(constructor)]
    pub fn new(width: u32, height: u32) -> Sample {
        Sample { s: scene::Scene::new(width as usize, height as usize), w: width as usize }
    }

    /// Slice `k` (0-based, nearest first) of `n`, RGBA 8-bit sRGB.
    pub fn frame(&self, k: u32, n: u32) -> Vec<u8> {
        let f = self.s.slice(k as usize, n as usize);
        let mut out = vec![0u8; f.w * f.h * 4];
        f.to_u8(&mut out, self.w * 4, PixelFormat::Rgba8, true);
        out
    }
}
