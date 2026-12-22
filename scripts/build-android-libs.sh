#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

profile=()
case "${1:---release}" in
  --debug) ;;
  --release) profile+=(--release) ;;
  *) echo "usage: $0 [--debug|--release]" >&2; exit 2 ;;
esac
if (( $# > 1 )); then exit 2; fi

bridge=android/core-bridge
libs=$bridge/src/main/jniLibs
cargo ndk --platform 29 -t arm64-v8a -t x86_64 -o "$libs" build \
  --locked -p yadori-ffi --lib "${profile[@]}"
cargo build --locked -p yadori-ffi --lib
cargo run --locked -p yadori-ffi --features bindgen --bin uniffi-bindgen -- \
  generate "$libs/arm64-v8a/libyadori_ffi.so" --language kotlin \
  --out-dir "$bridge/generated/uniffi" --no-format
