#!/usr/bin/env bash
# Compile a small C program against include/focus_stack.h and the static library, and run it: proves the header and
# the library agree (struct size, symbols, return codes) the way a C / Swift caller sees them.
#   scripts/c-smoke.sh [target-triple]     (default: the host)
set -euo pipefail
cd "$(dirname "$0")/.."
T="${1:-}"
if [ -n "$T" ]; then cargo build --release --locked -p focus-stack-ffi --lib --target "$T"; LIB="target/$T/release"; else cargo build --release --locked -p focus-stack-ffi --lib; LIB=target/release; fi
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
CC="${CC:-cc}"
LIBS="-lpthread -lm -ldl"
if [ "$(uname)" = Darwin ]; then LIBS="-framework CoreFoundation -framework Security"; fi
$CC -std=c11 -Wall -Werror -O1 -I crates/focus-stack-ffi/include scripts/c_smoke.c "$LIB/libfocus_stack_ffi.a" $LIBS -o "$TMP/smoke"
"$TMP/smoke"
