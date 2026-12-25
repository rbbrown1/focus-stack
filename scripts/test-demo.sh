#!/usr/bin/env bash
# Open demo/focus-stack.html from file:// in headless Chromium, Firefox and WebKit (Playwright), stack the built-in
# sample and a bracket of PNG files, and check the results against the focus-stack command on the same frames.
#   nix develop .#browsers --command scripts/test-demo.sh          (screenshots and results: target/demo-test/)
# BROWSERS="chromium firefox webkit" by default.
set -euo pipefail
cd "$(dirname "$0")/.."
out=target/demo-test
rm -rf "$out"; mkdir -p "$out"
cargo build --release --locked -q -p focus-stack-cli --bin focus-stack --example scene
target/release/examples/scene "$out/frames" 1500 1000 5 >/dev/null
# the command writes 16-bit PNG; ImageMagick rounds it to 8 bit (Pillow would truncate)
for m in pmax hybrid; do
  target/release/focus-stack -m "$m" -o "$out/cli-$m-16.png" "$out"/frames/slice-*.png
  magick "$out/cli-$m-16.png" -depth 8 "$out/cli-$m.png"
done
mkdir -p "$out/odd"; cp "$out/frames/slice-1.png" "$out/odd/"; magick "$out/frames/slice-2.png" -resize 50% "$out/odd/slice-2.png"
python3 -I scripts/test-demo.py "$PWD/demo/focus-stack.html" "$out"
