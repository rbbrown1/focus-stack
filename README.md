# focus-stack

Focus stacking in Rust: align a focus bracket and fuse it into one image that is sharp from front to back. A library,
a command-line tool, a C API for iOS and macOS (usable from Swift), and a WebAssembly build that runs in the browser.

![The nearest slice, the farthest slice, and the stacked result](docs/images/before-after.jpg)

*A synthetic bracket of five slices, made by the `scene` example. Left: the nearest slice. Middle: the farthest.
Right: all five stacked.*

A macro photo is only sharp in a thin slice of depth. Focus stacking takes a series of shots focused at different
depths and keeps the sharpest part of each.

## Try it in your browser

Download [`demo/focus-stack.html`](demo/focus-stack.html) (one file, about 280 KB) and open it. It works offline from
your disk, and your photos stay on your computer. Choose or drop a bracket (JPEG or PNG, in focus order by file name),
or press "Try the sample". It runs on one core, so it is slower than the command.

## Command

Install with Rust (recent stable) or Nix:

```sh
cargo install --git https://github.com/rbbrown1/focus-stack focus-stack-cli    # installs `focus-stack`
nix profile install github:rbbrown1/focus-stack
```

```sh
focus-stack -o stacked.jpg shot-*.jpg              # align and stack with the default method (pmax)
focus-stack -m hl -o stacked.tif shot-*.tif        # highlight method, 16-bit TIFF out
```

To try it without photos, make the synthetic bracket above, from a checkout:

```sh
cargo run --release -p focus-stack-cli --example scene -- sample     # sample/slice-1.png ... slice-5.png
cargo run --release -p focus-stack-cli -- -o stacked.png sample/slice-*.png
```

Input: JPEG, PNG or TIFF, 8 or 16 bit, all the same size, in focus order. Output: `.jpg` (8 bit), `.png` or `.tif`
(16 bit), with the first frame's colour profile (ICC). Exit status: 0 done, 1 failed (the message names the file),
2 bad arguments.

| Option | Default | |
|---|---|---|
| `-m, --method` | `pmax` | `pmax`, `dmap`, `hybrid` or `hl` (see below) |
| `-a, --align` | `ecc` | `ecc` (scale, shift, rotation), `shift`, or `none` |
| `--align-width` | 1600 | Fit the alignment on copies this many pixels wide |
| `-p, --power` | 1.5 | How strongly `pmax` prefers the sharpest slice |
| `-b, --blur` | 1.2 | Blur (px) before measuring sharpness; raise it for noisy frames |
| `--levels` | 6 | Pyramid levels |
| `-q, --quality` | 95 | JPEG quality |
| `--linear` | off | The frames are linear light, not sRGB |
| `-v, --verbose` | off | Timings and the alignment of each frame |

## Methods

| Method | How | Good for | Passes |
|---|---|---|---|
| `pmax` | Laplacian pyramid: at each scale and pixel, every slice is weighted by its local detail to the power 1.5, so the sharpest dominates without hard seams; the result is kept within the range the slices saw (no halos) | Most subjects | 1 |
| `dmap` | Depth map: finds the depth of best focus at each pixel (smoothed, so flat areas stay clean) and blends the two slices either side of it | Smooth subjects; truest colour and tone, softer fine detail | 2 |
| `hybrid` | `pmax` near depth edges, `dmap` elsewhere | Clean edges with `dmap`'s smooth areas | 2 |
| `hl` | `pmax`, with each bright highlight taken whole from the slice where it is sharpest | Polished metal, glass: clean reflections | 1, or 2 when there are highlights |

Two-pass methods need the same frames again, in the same order; the command reads the files twice.

## How it works

Each frame is aligned and fused as it arrives, then dropped, so memory does not grow with the number of frames
(except for `dmap` and `hybrid`, which keep 4 bytes per pixel per frame).

Alignment (`ecc`) fits a grey copy of each frame, at most 1600 px wide, to the previous frame as aligned, with ECC
(enhanced correlation coefficient, as in OpenCV's `findTransformECC`). The fit is affine: scale for focus breathing
(the image growing as focus moves), shift and small rotation. The frame is then warped once at full size. A fit that
fails or jumps implausibly keeps the previous frame's map. `shift` finds a shift only, by phase correlation.

Frames are converted to linear light and everything runs in `f32`, so 16-bit input costs no more memory than 8-bit.
Work is spread over all cores with rayon. The filters, pyramid, warp and border rules follow OpenCV's, and the tests
check the results against OpenCV reference outputs.

## Limits

* Frames must be the same size and in focus order.
* Alignment is affine. Perspective change, parallax around tall subjects and anything that moved between shots are not
  corrected; they show as ghosts or soft seams.
* No RAW decoding: develop RAW files to 16-bit TIFF first.
* No retouching. If a method gets an area wrong, try another method.
* In the browser, wasm32's 4 GB memory limit caps a `pmax` stack at about 48 MP, and less on phones.

## Speed and memory

`scripts/bench.sh` on synthetic brackets, default `pmax` with ECC alignment, 16 threads on a 16-core x86-64 laptop
CPU, Linux:

| Stack | Decode | Align | Fuse | Encode | Total | Peak heap |
|---|---|---|---|---|---|---|
| 12 frames, 24 MP | 0.28 s | 1.03 s | 3.22 s | 0.30 s | 4.9 s | 2.0 GB |
| 10 frames, 48 MP | 0.52 s | 1.56 s | 5.92 s | 0.65 s | 8.9 s | 4.1 GB |

That is about 85 bytes per output pixel for `pmax` and `hl`, whatever the number of frames. Browser figures are in
[docs/wasm.md](docs/wasm.md).

## Library

```toml
[dependencies]
focus-stack = { git = "https://github.com/rbbrown1/focus-stack" }
```

```rust
use focus_stack::{FocusStack, Options, Pass, PixelFormat};

let mut stack = FocusStack::new(width, height, Options::default())?;
loop {
    for frame in &frames {                        // 8-bit sRGB RGB, in focus order
        stack.add_u8(frame, width * 3, PixelFormat::Rgb8, true)?;
    }
    if stack.end_pass()? == Pass::Done {          // two-pass methods ask for the frames again
        break;
    }
}
let image = stack.finish()?;                      // linear RGB, f32
image.to_u8(&mut out, width * 3, PixelFormat::Rgb8, true);
```

Frames can be decoded one at a time and dropped after `add_u8` (or `add_u16`, or `add_frame` for linear `f32`).
Examples: [`stack_folder`](crates/focus-stack/examples/stack_folder.rs) stacks a folder of JPEG or PNG files;
[`custom_options`](crates/focus-stack/examples/custom_options.rs) runs every method with custom options.

## C and Swift (iOS, macOS)

The header is [`crates/focus-stack-ffi/include/focus_stack.h`](crates/focus-stack-ffi/include/focus_stack.h), also a
Clang module `FocusStack`.

```c
FSOptions o; fs_options_default(&o);
FSStack *s = fs_begin(width, height, &o);
do {
    for (int i = 0; i < n; i++) fs_add_frame(s, frames[i], bytes_per_row, FS_PIXEL_BGRA8);
} while (fs_end_pass(s) == FS_AGAIN);
fs_finish(s, out, bytes_per_row, FS_PIXEL_BGRA8);   /* negative = error, see fs_last_error(s) */
fs_free(s);
```

```swift
import FocusStack

let s = fs_begin(UInt32(width), UInt32(height), nil)
repeat {
    for buf in frames { fs_add_frame(s, buf, bytesPerRow, UInt32(FS_PIXEL_BGRA8)) }  // e.g. a CVPixelBuffer's base address
} while fs_end_pass(s) == FS_AGAIN
fs_finish(s, &out, bytesPerRow, UInt32(FS_PIXEL_BGRA8))
fs_free(s)
```

`FS_PIXEL_RGBA16` and `FS_PIXEL_RGB16` take and give 16-bit samples in native byte order, passed as a 2-byte aligned
`uint8_t *` with the stride in bytes. Frames and output may use different formats.

On a Mac with Xcode and rustup, `scripts/build-xcframework.sh` builds `build/FocusStack.xcframework` (iOS, iOS
simulator and macOS, Apple silicon; `IOS_MIN` and `MACOS_MIN` set the deployment targets, 18.0 and 15.0 by default).
Add it to an Xcode target with "Do Not Embed": it is a static library.

## WebAssembly

`crates/focus-stack-wasm` wraps the streaming stacker in a small wasm-bindgen API (`Stack`, `StackOptions`), in plain,
SIMD and multi-threaded builds:

```sh
nix develop .#wasm --command scripts/build-demo.sh     # demo/focus-stack.html, everything inline
nix develop .#wasm --command scripts/build-wasm.sh     # demo/pkg/{plain,simd,threads}/ for your own page
```

The API, the builds, hosting, speed and memory limits are in [docs/wasm.md](docs/wasm.md).

## Build and test

```sh
nix develop                                   # or a recent stable Rust and a C compiler
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
scripts/c-smoke.sh                            # compiles a C program against the header and runs it
nix build                                     # the command; the build runs the tests
```

The WebAssembly crate is a separate workspace: `cd crates/focus-stack-wasm && cargo test --release`.
On Linux, `nix develop .#browsers --command scripts/test-demo.sh` opens the single-file demo from `file://` in headless
Chromium, Firefox and WebKit and checks its output against the command. All test images are synthetic.

## Contributing

Issues and pull requests are welcome. Please run the tests, clippy and `cargo fmt` before sending a change. If a change
alters the output on purpose, re-record the fingerprints with
`FS_GOLDEN_PRINT=1 cargo test --release --test regression -- --nocapture` and say why in the pull request. Test
images must be synthetic or freely licensed.

## Licence

MIT, see [LICENSE](LICENSE). Third-party crates and the papers the methods come from:
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
