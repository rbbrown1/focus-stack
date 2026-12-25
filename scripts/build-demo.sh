#!/usr/bin/env bash
# Build demo/focus-stack.html: the browser demo as ONE self-contained file that works when opened straight from disk
# (file://), offline, and from any static host. The WebAssembly module (single-thread SIMD build, gzipped, base64),
# wasm-bindgen's glue and the worker are all inline; nothing else is loaded.
#   nix develop .#wasm --command scripts/build-demo.sh
# Source: demo/src/focus-stack.html. Same toolchain (flake.lock) in, same file out.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
crate=crates/focus-stack-wasm
out=target/demo
# --remap-path-prefix keeps build paths (home, checkout) out of the module's panic messages
flags="-C target-feature=+simd128 -C link-arg=--max-memory=4294967296 --remap-path-prefix=$root=/focus-stack --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$(rustc --print sysroot)=/rustc"
(cd $crate && RUSTFLAGS="$flags" cargo build --release --locked --lib --target wasm32-unknown-unknown \
    --target-dir target/wasm-demo --no-default-features)
rm -rf "$out"; mkdir -p "$out"
wasm-bindgen --target no-modules --no-typescript --out-dir "$out" "$crate/target/wasm-demo/wasm32-unknown-unknown/release/focus_stack_wasm.wasm"
wasm-opt -O3 --strip-debug --strip-producers --enable-simd --enable-bulk-memory --enable-bulk-memory-opt --enable-sign-ext \
  --enable-mutable-globals --enable-nontrapping-float-to-int --enable-reference-types --enable-multivalue \
  "$out/focus_stack_wasm_bg.wasm" -o "$out/focus_stack_wasm.opt.wasm"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
# the crates compiled into the module, for the notice at the top of the page
(cd $crate && cargo tree --locked -e normal,no-proc-macro --target wasm32-unknown-unknown --no-default-features \
    --prefix none -f '{p} ({l})') | sed 's/ (\*)$//; s| (/[^)]*)||' | LC_ALL=C sort -u > "$out/crates.txt"
node scripts/inline-demo.mjs "$out/focus_stack_wasm.js" "$out/focus_stack_wasm.opt.wasm" demo/src/focus-stack.html \
  demo/focus-stack.html "$version" LICENSE "$out/crates.txt"
