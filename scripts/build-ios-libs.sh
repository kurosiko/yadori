#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

profile=()
profile_dir="debug"
sim_only=false
universal_sim=false
bindgen_only=false

while (( $# > 0 )); do
  case "$1" in
    --debug) profile=(); profile_dir="debug"; shift ;;
    --release) profile=(--release); profile_dir="release"; shift ;;
    --sim-only) sim_only=true; shift ;;
    --universal-sim) universal_sim=true; shift ;;
    --bindgen-only) bindgen_only=true; shift ;;
    *)
      echo "usage: $0 [--debug|--release] [--sim-only] [--universal-sim] [--bindgen-only]" >&2
      exit 2
      ;;
  esac
done

host_os="$(uname -s)"
if [[ "$bindgen_only" != "true" && "$host_os" != "Darwin" ]]; then
  echo "error: XCFramework generation requires macOS with Xcode (detected: $host_os)." >&2
  echo "hint: run with --bindgen-only on Linux to generate ios/Generated/yadori_ffi.swift." >&2
  exit 1
fi

base_target="$(cargo metadata --format-version 1 --no-deps --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage/swift" "$stage/headers" ios/Generated

# Generate Swift UniFFI bindings from the host shared library.
cargo build --locked -p yadori-ffi --lib
if [[ "$host_os" == "Darwin" ]]; then
  host_lib="$base_target/debug/libyadori_ffi.dylib"
else
  host_lib="$base_target/debug/libyadori_ffi.so"
fi

cargo run --locked -p yadori-ffi --features bindgen --bin uniffi-bindgen -- \
  generate "$host_lib" --language swift --out-dir "$stage/swift" --no-format

cp "$stage/swift/yadori_ffi.swift" ios/Generated/yadori_ffi.swift
# Work around UniFFI 0.33 leaking Swift backtick escaping (e.g. `open`) into C vtable struct fields.
python3 - "$stage/swift/yadori_ffiFFI.h" "$stage/headers/yadori_ffiFFI.h" <<'PY'
import pathlib, re, sys
src, dst = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
out = []
for line in src.read_text(encoding="utf-8").splitlines(keepends=True):
    if not line.lstrip().startswith("//"):
        line = re.sub(r"`([A-Za-z_][A-Za-z0-9_]*)`", r"\1", line)
    out.append(line)
dst.write_text("".join(out), encoding="utf-8")
PY
cp "$stage/swift/yadori_ffiFFI.modulemap" "$stage/headers/module.modulemap"

if [[ "$bindgen_only" == "true" ]]; then
  echo "Generated ios/Generated/yadori_ffi.swift (bindgen-only mode)."
  exit 0
fi

export IPHONEOS_DEPLOYMENT_TARGET=17.0

xcf_args=()

if [[ "$sim_only" != "true" ]]; then
  CARGO_TARGET_DIR="$base_target/ios-aarch64-apple-ios" \
    cargo build --locked -p yadori-ffi --lib --target aarch64-apple-ios ${profile[@]+"${profile[@]}"}
  xcf_args+=(
    -library "$base_target/ios-aarch64-apple-ios/aarch64-apple-ios/$profile_dir/libyadori_ffi.a"
    -headers "$stage/headers"
  )
fi

CARGO_TARGET_DIR="$base_target/ios-aarch64-apple-ios-sim" \
  cargo build --locked -p yadori-ffi --lib --target aarch64-apple-ios-sim ${profile[@]+"${profile[@]}"}
sim_lib="$base_target/ios-aarch64-apple-ios-sim/aarch64-apple-ios-sim/$profile_dir/libyadori_ffi.a"

if [[ "$universal_sim" == "true" ]]; then
  CARGO_TARGET_DIR="$base_target/ios-x86_64-apple-ios" \
    cargo build --locked -p yadori-ffi --lib --target x86_64-apple-ios ${profile[@]+"${profile[@]}"}
  x86_sim_lib="$base_target/ios-x86_64-apple-ios/x86_64-apple-ios/$profile_dir/libyadori_ffi.a"
  mkdir -p "$stage/sim-universal"
  lipo -create "$sim_lib" "$x86_sim_lib" -output "$stage/sim-universal/libyadori_ffi.a"
  sim_lib="$stage/sim-universal/libyadori_ffi.a"
fi

xcf_args+=(
  -library "$sim_lib"
  -headers "$stage/headers"
)

rm -rf ios/YadoriCoreFFI.xcframework
xcodebuild -create-xcframework "${xcf_args[@]}" -output ios/YadoriCoreFFI.xcframework
echo "Built ios/YadoriCoreFFI.xcframework and ios/Generated/yadori_ffi.swift ($profile_dir)."
