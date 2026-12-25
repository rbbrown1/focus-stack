# Golden fixtures

Reference inputs and outputs on synthetic 128 x 96 frames, made with an OpenCV / NumPy implementation of the methods:
`stack.in0..2` (three focus slices), `stack.pmax / dmap / hybrid` (the reference fusion of them), and
`ecc.ref / ecc.moved / ecc.json` (a frame, the same frame under a known affine map, and OpenCV's `findTransformECC`
result). Format: little-endian u32 width, height, channels, then f32 pixels. `tests/golden.rs` checks the library
against them within the tolerances there.
