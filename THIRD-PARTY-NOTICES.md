# Third-party notices

focus-stack is MIT licensed (see [LICENSE](LICENSE)). Its builds (the `focus-stack` command, the static library in
the XCFramework, the WebAssembly module and `demo/focus-stack.html`) include compiled code from the Rust crates below,
each under its own licence. `cargo tree -e normal -f '{p} {l}'` lists them for a build.

| Licence | Crates |
|---|---|
| MIT or Apache-2.0 (some also Zlib, 0BSD, BSD-2-Clause or Unlicense) | `rayon`, `rayon-core`, `crossbeam-*`, `either`, `rustfft`, `num-*`, `primal-check`, `strength_reduce`, `transpose`, `matrixmultiply`, `rawpointer`, `typenum`, `bytemuck`, `wide`, `cfg-if`; WebAssembly: `wasm-bindgen`, `wasm-bindgen-shared`, `js-sys`, `web-sys`, `wasm_sync`, `futures-*`, `pin-project-lite`; the command's image codecs: `image`, `png`, `zune-jpeg`, `zune-core`, `flate2`, `miniz_oxide`, `fdeflate`, `crc32fast`, `weezl`, `half`, `zerocopy`, `byteorder-lite`, `adler2`, `bitflags`, `quick-error` |
| (MIT or Apache-2.0) and Unicode-3.0 | `unicode-ident` (WebAssembly) |
| Apache-2.0 | `nalgebra`, `simba`, `approx`; `wasm-bindgen-rayon` (WebAssembly threads build) |
| MIT | `tiff`, `fax`, `simd-adler32` (the command); `slab` (WebAssembly threads build) |
| BSD-3-Clause or Apache-2.0 | `moxcms`, `pxfm` (colour management in `image`) |
| (MIT or Apache-2.0) and IJG | `jpeg-encoder` (the command's JPEG output) |

The command's JPEG encoder (`jpeg-encoder`) is based in part on the work of the Independent JPEG Group.

Used only to build or test, not in any binary: `syn`, `quote`, `proc-macro2`, `nalgebra-macros`,
`zerocopy-derive`, `wasm-bindgen-macro*`, `bumpalo`, `autocfg`, `serde_json`.

## Methods

* Laplacian pyramid: P. J. Burt and E. H. Adelson, "The Laplacian Pyramid as a Compact Image Code", IEEE Transactions
  on Communications, 1983.
* ECC alignment: G. D. Evangelidis and E. Z. Psarakis, "Parametric Image Alignment Using Enhanced Correlation
  Coefficient Maximization", IEEE TPAMI, 2008.
