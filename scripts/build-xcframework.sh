#!/usr/bin/env bash
# Build build/FocusStack.xcframework (static library + C header + Clang module "FocusStack") for
# iOS devices (aarch64-apple-ios), the iOS simulator on Apple silicon (aarch64-apple-ios-sim) and macOS (aarch64-apple-darwin).
# Run on a Mac with Xcode and rustup (the targets are added if missing). Swift: `import FocusStack`.
#   scripts/build-xcframework.sh            # release
#   IOS_MIN=18.0 MACOS_MIN=15.0 scripts/build-xcframework.sh
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || { echo "cargo not found (install rustup: https://rustup.rs)" >&2; exit 1; }
command -v xcodebuild >/dev/null || { echo "xcodebuild not found (needs Xcode)" >&2; exit 1; }

export IPHONEOS_DEPLOYMENT_TARGET="${IOS_MIN:-18.0}"
export MACOSX_DEPLOYMENT_TARGET="${MACOS_MIN:-15.0}"
TARGETS=(aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin)

if command -v rustup >/dev/null; then rustup target add "${TARGETS[@]}" >/dev/null; fi
for t in "${TARGETS[@]}"; do
  echo "== $t"
  cargo build --release --locked -p focus-stack-ffi --lib --target "$t"
done

OUT=build
rm -rf "$OUT/include" "$OUT/FocusStack.xcframework"
mkdir -p "$OUT/include"
cp crates/focus-stack-ffi/include/focus_stack.h crates/focus-stack-ffi/include/module.modulemap "$OUT/include/"

args=()
for t in "${TARGETS[@]}"; do args+=(-library "target/$t/release/libfocus_stack_ffi.a" -headers "$OUT/include"); done
xcodebuild -create-xcframework "${args[@]}" -output "$OUT/FocusStack.xcframework"
echo "built $OUT/FocusStack.xcframework"
ls -l target/*/release/libfocus_stack_ffi.a
