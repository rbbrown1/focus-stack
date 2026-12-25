# WebAssembly

`crates/focus-stack-wasm` puts the streaming stacker (alignment and fusion) behind a small
[wasm-bindgen](https://github.com/rustwasm/wasm-bindgen) API. `demo/focus-stack.html` is a browser demo built on it.

## The single-file demo

`demo/focus-stack.html` is one self-contained file of about 280 KB: the WebAssembly module (gzipped, base64), the
wasm-bindgen glue and the worker are inline, and it loads nothing else. It works opened from disk (`file://`),
offline, and from any static host; `.github/workflows/pages.yml` publishes it to GitHub Pages.

Browsers refuse several things on `file://`, so:

* the module is a string in the page, unpacked with `atob` and `DecompressionStream("gzip")`, not fetched;
* the worker is made from a `Blob` URL of a script block in the page, and runs wasm-bindgen's `no-modules` glue;
* photos are decoded on the page (`createImageBitmap`, EXIF orientation applied) and sent to the worker as
  `ImageBitmap`s, because Safari does not let a worker read the page's files on `file://`;
* it runs on one thread: threads need `SharedArrayBuffer`, which needs cross-origin isolation headers, which a local
  file cannot have.

It needs WebAssembly SIMD, `DecompressionStream` and `OffscreenCanvas`: Chrome or Edge 91+, Firefox 113+, Safari
16.4+. Add `#png` to the address to get a PNG instead of a JPEG (quality 95).

```sh
nix develop .#wasm --command scripts/build-demo.sh        # demo/focus-stack.html, from demo/src/focus-stack.html
nix develop .#browsers --command scripts/test-demo.sh     # Linux: test it in headless Chromium, Firefox, WebKit
```

The build is reproducible: the same `flake.lock` gives the same file. `scripts/test-demo.sh` opens the page from
`file://` in each browser, stacks the built-in sample and a bracket of PNG files made by the `scene` example, and
compares the downloaded results with the `focus-stack` command on the same frames (within one 8-bit level for PNG
output; JPEG adds its own error).

## Builds for your own page

```sh
nix develop .#wasm --command scripts/build-wasm.sh      # demo/pkg/{plain,simd,threads}/ (ES modules, --target web)
node scripts/serve-demo.mjs                              # http://localhost:8080/bench.html, with COOP / COEP headers
```

The `wasm` dev shell has nightly Rust with `rust-src` and the `wasm32-unknown-unknown` target, `wasm-bindgen-cli`
(the same version the crate pins, 0.2.130), `wasm-opt` (binaryen), Node and Chromium. Without Nix: install a nightly
toolchain (`rustup toolchain install nightly -c rust-src -t wasm32-unknown-unknown`),
`cargo install wasm-bindgen-cli --version 0.2.130` and binaryen, then run the same scripts.

| Build | Rust target features | Use when |
|---|---|---|
| `threads` | `+simd128,+atomics,+bulk-memory`, shared memory, `-Z build-std` (nightly), [wasm-bindgen-rayon](https://github.com/RReverser/wasm-bindgen-rayon) | the page is cross-origin isolated (`crossOriginIsolated`) |
| `simd` | `+simd128` | otherwise; the single-file demo uses this one |
| `plain` | rustc's defaults | the browser has no WebAssembly SIMD |

After `wasm-opt -O3` the modules are 525 KB (plain), 563 KB (simd) and 598 KB (threads), about 190 KB gzipped. All
are linked with a 4 GB maximum memory, wasm32's limit. `DECODE=1` adds the crate's `decode` feature (JPEG and PNG
decoding in Rust: `decode()` and `Stack.addEncoded()`), for use outside a browser; the demo lets the browser
decode instead.

## API

```js
import init, { Stack, StackOptions, initThreadPool } from "./pkg/threads/focus_stack_wasm.js";
await init();
await initThreadPool(navigator.hardwareConcurrency);       // threads build only
const o = new StackOptions();
o.method = "pmax";                                         // pmax | hybrid | dmap | hl
o.align = "ecc";                                           // ecc | shift | none; also levels, power, blur, alignWidth
const st = new Stack(width, height, o);
do {
  for (const rgba of frames) st.addRgba(rgba);             // ImageData.data, in focus order
} while (st.endPass());                                     // true: add the same frames again (dmap, hybrid, hl)
const out = st.finish();                                   // Uint8Array, RGBA 8-bit sRGB
```

Also: `addEncoded(bytes)` and `decode(bytes)` (with `decode`), `synthFrame(w, h, k, n)` (the speed test's synthetic
bracket), `new Sample(w, h).frame(k, n)` (the demo's sample: marbles on tilted graph paper, `src/scene.rs`), `build()`,
`threads()` and `memoryBytes()`. Run it in a Web Worker: the threads build must not block the main thread, and a
worker keeps the page responsive. For two-pass methods the demo decodes the files a second time rather than keep every
frame in memory.

## Threads

The threads build needs `SharedArrayBuffer`, which a page only has when it is cross-origin isolated: served with
`Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`. `scripts/serve-demo.mjs`
sends both, for the speed test (`demo/bench.html`, which picks the best build the page allows). To use threads on your
own site, serve the `threads` build with those two headers, or add them with a service worker on hosts that cannot set
headers. A local file is never cross-origin isolated.

## Speed

`node scripts/wasm-bench.mjs` stacks the same synthetic bracket (`synthFrame`) through the same calls natively
(`crates/focus-stack-wasm/examples/bench.rs`) and in headless Chromium (`demo/bench.html`), ECC alignment on, frame
generation not timed. Seconds and peak memory (native: process RSS; WebAssembly: linear memory, which never shrinks),
on a 16-core x86-64 laptop CPU, Linux, Chromium 159:

| Stack | native, 32 threads | native, 1 thread | wasm plain | wasm SIMD | wasm threads (32) |
|---|---|---|---|---|---|
| 12 MP x 8, pmax | 2.3 s, 0.9 GB | 13.8 s, 0.9 GB | 16.9 s, 1.0 GB | 15.4 s, 1.0 GB | 3.1 s, 1.1 GB |
| 24 MP x 8, pmax | 3.4 s, 1.7 GB | 15.5 s, 1.7 GB | 21.3 s, 1.9 GB | 19.0 s, 1.9 GB | 3.5 s, 2.0 GB |
| 12 MP x 8, hybrid | 3.5 s, 1.3 GB | 22.9 s, 1.2 GB | 33.9 s, 1.3 GB | 23.5 s, 1.3 GB | 5.8 s, 1.4 GB |

`node scripts/wasm-bench.mjs 4000x3000:8:pmax 6000x4000:8:pmax 4000x3000:8:hybrid` gives this table. One
WebAssembly thread with SIMD runs at 0.8 to 1.0 times native single-thread speed.

## Limits

* wasm32 addresses at most 4 GB. A pmax stack needs about 90 bytes per output pixel; dmap and hybrid add 4 bytes
  per pixel per frame. In desktop Chromium a 48 MP pmax stack (`8000x6000:8:pmax`, threads build) fits; 54 MP
  (`9000x6000:8:pmax`) runs out of memory.
* Running out of memory aborts the module; the demo page then says so and starts a fresh one.
* The demo scales photos down to fit before it starts (the Size menu, or automatically from the figures above), with a
  1.2 GB budget on phones and tablets, where browsers give a tab much less memory.
* Threads need cross-origin isolation and a browser with nested workers (Chrome, Edge, Firefox, Safari 16.4+).
