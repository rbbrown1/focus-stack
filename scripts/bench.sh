#!/usr/bin/env bash
# Time and peak memory per stage (decode, align, fuse, encode) of whole stacks, on synthetic focus brackets (made once,
# cached) and, if FS_BENCH_REAL is set, on a directory of your own frames.
#   nix develop -c scripts/bench.sh                 # 12 x 24 MP synthetic, pmax
#   FS_BENCH_SIZES="6000x4000x12 8000x6000x10" FS_BENCH_METHODS="pmax hl" FS_BENCH_REAL=DIR scripts/bench.sh
# Env: FS_BENCH_DIR (cache and outputs, default target/bench), FS_BENCH_TAG (names the .f32 dumps of the results,
# default the commit), RAYON_NUM_THREADS (default 16). Compare the dumps of two runs with
#   cargo run --release -p focus-stack-cli --example stages cmp A.f32 B.f32
set -euo pipefail
cd "$(dirname "$0")/.."
DIR=${FS_BENCH_DIR:-target/bench}
TAG=${FS_BENCH_TAG:-$(git rev-parse --short HEAD)$(git diff --quiet HEAD -- crates Cargo.toml || echo -dirty)}
export RAYON_NUM_THREADS=${RAYON_NUM_THREADS:-16}
mkdir -p "$DIR/out"
cargo build --release -q -p focus-stack-cli --example stages
BIN=target/release/examples/stages
for s in ${FS_BENCH_SIZES:-6000x4000x12}; do
  IFS=x read -r w h n <<<"$s"
  d="$DIR/synth-$s"
  [ -f "$d/slice$(printf %02d $((n - 1))).jpg" ] || "$BIN" synth "$d" "$w" "$h" "$n" 2>/dev/null
  for m in ${FS_BENCH_METHODS:-pmax}; do
    echo "== synthetic $s $m ($TAG)"
    "$BIN" run -m "$m" --dump "$DIR/out/synth-$s-$m-$TAG.f32" "$d"/slice*.jpg
  done
done
if [ -n "${FS_BENCH_REAL:-}" ]; then
  for m in ${FS_BENCH_METHODS:-pmax}; do
    echo "== real $(basename "$FS_BENCH_REAL") $m ($TAG)"
    # shellcheck disable=SC2046
    "$BIN" run -m "$m" --dump "$DIR/out/real-$(basename "$FS_BENCH_REAL")-$m-$TAG.f32" $(ls -d "$FS_BENCH_REAL"/*.{jpg,jpeg,JPG,tif,tiff,png} 2>/dev/null | sort)
  done
fi
