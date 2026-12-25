//! Focus stacking: align a focus bracket and fuse it into one image that is sharp throughout.
//!
//! Pure Rust (no OpenCV): images are row-major `f32` buffers in linear light, work is spread over cores with rayon.
//!
//! * [`FocusStack`]: the streaming API. Frames go in one at a time, are aligned to the first and fused at once, so
//!   memory stays near the output size whatever the frame count.
//! * [`Stacker`]: the same fusion for frames that are already aligned.
//! * [`stack`], [`stack_pmax`], [`stack_dmap`], [`stack_hl`]: batch helpers for frames already in memory.
//! * [`Method`]: [`Pmax`](Method::Pmax) (pyramid, the default), [`Dmap`](Method::Dmap) (depth map),
//!   [`Hybrid`](Method::Hybrid), [`Hl`](Method::Hl) (highlight-safe).
//!
//! ```
//! use focus_stack::{FocusStack, Options, Pass, PixelFormat};
//!
//! # fn main() -> Result<(), focus_stack::Error> {
//! let (w, h) = (64, 48);
//! let frames = vec![vec![128u8; w * h * 4]; 3]; // BGRA8 frames, in focus order
//! let mut st = FocusStack::new(w, h, Options::default())?;
//! loop {
//!     for f in &frames {
//!         st.add_u8(f, w * 4, PixelFormat::Bgra8, true)?;
//!     }
//!     if st.end_pass()? == Pass::Done {
//!         break; // Dmap, Hybrid and Hl may ask for a second pass over the same frames
//!     }
//! }
//! let out = st.finish()?; // linear RGB
//! let mut bgra = vec![0u8; w * h * 4];
//! out.to_u8(&mut bgra, w * 4, PixelFormat::Bgra8, true);
//! # Ok(()) }
//! ```
#![warn(missing_docs)]
#![allow(
    clippy::needless_range_loop,
    clippy::type_complexity,
    clippy::manual_is_multiple_of,
    clippy::precedence,
    clippy::too_many_arguments
)] // numeric code keeps the OpenCV shape
pub mod align;
mod fuse;
mod measure;
pub mod ops;
mod pixels;
mod stream;

pub use align::{
    AlignMode, Aligner, align, align_shift, align_with, ecc_affine, ecc_affine_from, ecc_affine_masked, ecc_align,
};
pub use fuse::{Method, stack, stack_dmap, stack_hl, stack_pmax};
pub use measure::{depth_tiles, luma, sharpness};
pub use pixels::{PixelFormat, PixelFormat16, linear_to_srgb, srgb_to_linear};
pub use stream::{Error, FocusStack, Options, Pass, Stacker};

/// Linear RGB image, row-major, 3 floats per pixel.
#[derive(Clone, Debug, PartialEq)]
pub struct Rgb {
    /// Width in pixels.
    pub w: usize,
    /// Height in pixels.
    pub h: usize,
    /// Pixels, `w * h` of them, row by row.
    pub px: Vec<[f32; 3]>,
}

impl Rgb {
    /// A black image.
    pub fn new(w: usize, h: usize) -> Self {
        Rgb { w, h, px: vec![[0.0; 3]; w * h] }
    }
    /// The pixel at column `x`, row `y`.
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> [f32; 3] {
        self.px[y * self.w + x]
    }
}

/// One-channel float image.
#[derive(Clone, Debug, PartialEq)]
pub struct Gray {
    /// Width in pixels.
    pub w: usize,
    /// Height in pixels.
    pub h: usize,
    /// Values, `w * h` of them, row by row.
    pub v: Vec<f32>,
}
