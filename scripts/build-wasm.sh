#!/usr/bin/env bash
# Build the WebAssembly module into demo/pkg/<variant>/ (wasm-bindgen --target web, wasm-opt -O3): ES modules for your
# own page, and what the speed test (demo/bench.html, scripts/wasm-bench.mjs) loads. The single-file demo is
# scripts/build-demo.sh.
#   nix develop .#wasm --command scripts/build-wasm.sh            # all three (the speed test picks the best one)
#   nix develop .#wasm --command scripts/build-wasm.sh simd       # just one
# Variants: plain (rustc's default wasm32 features, no SIMD), simd (+simd128), threads (+simd128, atomics, rayon on Web
# Workers; nightly -Z build-std). Set DECODE=1 to include the JPEG / PNG decoder (decode(), Stack.addEncoded()).
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
crate=crates/focus-stack-wasm
variants=("$@"); [ ${#variants[@]} -eq 0 ] && variants=(plain simd threads)
features=(); [ "${DECODE:-0}" = 1 ] || features=(--no-default-features)
mem="-C link-arg=--max-memory=4294967296 --remap-path-prefix=$root=/focus-stack --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$(rustc --print sysroot)=/rustc"   # 4 GB: wasm32's ceiling; no build paths in the module
base=(--enable-bulk-memory --enable-bulk-memory-opt --enable-sign-ext --enable-mutable-globals --enable-nontrapping-float-to-int --enable-reference-types --enable-multivalue)

for v in "${variants[@]}"; do
  extra=(); feat=("${features[@]}")
  case $v in
    plain)   flags="$mem"; opt=() ;;
    simd)    flags="-C target-feature=+simd128 $mem"; opt=(--enable-simd) ;;
    threads) flags="-C target-feature=+simd128,+atomics,+bulk-memory,+mutable-globals $mem -C link-arg=--shared-memory -C link-arg=--import-memory"
             for s in __wasm_init_tls __tls_size __tls_align __tls_base; do flags+=" -C link-arg=--export=$s"; done
             extra=(-Z build-std=panic_abort,std); feat+=(--features threads); opt=(--enable-simd --enable-threads) ;;
    *) echo "unknown variant $v (plain, simd, threads)" >&2; exit 2 ;;
  esac
  echo "== $v"
  (cd $crate && RUSTFLAGS="$flags" cargo build --release --lib --target wasm32-unknown-unknown \
      --target-dir "target/wasm-$v" "${feat[@]}" "${extra[@]}")
  out=demo/pkg/$v
  rm -rf "$out"; mkdir -p "$out"
  wasm-bindgen --target web --out-dir "$out" "$crate/target/wasm-$v/wasm32-unknown-unknown/release/focus_stack_wasm.wasm"
  wasm-opt -O3 --strip-debug --strip-producers "${base[@]}" "${opt[@]}" "$out/focus_stack_wasm_bg.wasm" -o "$out/focus_stack_wasm_bg.wasm"
  ls -l "$out/focus_stack_wasm_bg.wasm" | awk -v v="$v" '{printf "%s: %.0f KB\n", v, $5/1024}'
done
