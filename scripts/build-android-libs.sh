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

base_target="$(cargo metadata --format-version 1 --no-deps --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
bridge=android/core-bridge
libs=$bridge/src/main/jniLibs
# A cached profile's artifact can predate the other profile in jniLibs.
# Stage in an empty directory so cargo-ndk cannot skip it based on mtime.
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

# Build both ABIs concurrently with separate target dirs so giant crates
# (cranelift-codegen / wasmtime / link) overlap across CPU cores without lock contention.
total_jobs="${CARGO_BUILD_JOBS:-$(nproc 2>/dev/null || echo 4)}"
abi_jobs=$(( (total_jobs + 1) / 2 ))
(( abi_jobs < 1 )) && abi_jobs=1

build_abi() {
  local abi="$1"
  mkdir -p "$stage/out-$abi"
  CARGO_TARGET_DIR="$base_target/abi-$abi" CARGO_BUILD_JOBS="$abi_jobs" \
    cargo ndk --platform 29 -t "$abi" -o "$stage/out-$abi" build \
    --locked -p yadori-ffi --lib "${profile[@]}"
}

build_abi arm64-v8a &
pid_arm64=$!
build_abi x86_64 &
pid_x86_64=$!

rc=0
wait "$pid_arm64" || rc=$?
wait "$pid_x86_64" || rc=$?
if (( rc != 0 )); then
  exit "$rc"
fi

for abi in arm64-v8a x86_64; do
  mkdir -p "$libs/$abi"
  cp "$stage/out-$abi/$abi/libyadori_ffi.so" "$libs/$abi/libyadori_ffi.so"
  if [[ -n "$keep_symbols_dir" ]]; then
    mkdir -p "$keep_symbols_dir/$abi"
    cp "$stage/out-$abi/$abi/libyadori_ffi.so" "$keep_symbols_dir/$abi/libyadori_ffi.so"
  fi
done
cargo build --locked -p yadori-ffi --lib
cargo run --locked -p yadori-ffi --features bindgen --bin uniffi-bindgen -- \
  generate "$libs/arm64-v8a/libyadori_ffi.so" --language kotlin \
  --out-dir "$bridge/generated/uniffi" --no-format
