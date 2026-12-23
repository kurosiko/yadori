#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

profile=()
keep_symbols_dir=""
while (( $# > 0 )); do
  case "$1" in
    --debug) profile=(); shift ;;
    --release) profile=(--release); shift ;;
    --keep-symbols)
      shift
      if (( $# == 0 )); then
        echo "usage: $0 [--debug|--release] [--keep-symbols <dir>]" >&2
        exit 2
      fi
      keep_symbols_dir="$1"
      shift
      ;;
    *)
      echo "usage: $0 [--debug|--release] [--keep-symbols <dir>]" >&2
      exit 2
      ;;
  esac
done

bridge=android/core-bridge
libs=$bridge/src/main/jniLibs
# A cached profile's artifact can predate the other profile in jniLibs.
# Stage in an empty directory so cargo-ndk cannot skip it based on mtime.
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cargo ndk --platform 29 -t arm64-v8a -t x86_64 -o "$stage" build \
  --locked -p yadori-ffi --lib "${profile[@]}"
for abi in arm64-v8a x86_64; do
  mkdir -p "$libs/$abi"
  cp "$stage/$abi/libyadori_ffi.so" "$libs/$abi/libyadori_ffi.so"
  if [[ -n "$keep_symbols_dir" ]]; then
    mkdir -p "$keep_symbols_dir/$abi"
    cp "$stage/$abi/libyadori_ffi.so" "$keep_symbols_dir/$abi/libyadori_ffi.so"
  fi
done
cargo build --locked -p yadori-ffi --lib
cargo run --locked -p yadori-ffi --features bindgen --bin uniffi-bindgen -- \
  generate "$libs/arm64-v8a/libyadori_ffi.so" --language kotlin \
  --out-dir "$bridge/generated/uniffi" --no-format
