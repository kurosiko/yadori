#!/usr/bin/env bash
# Re-select a cached profile after a newer library has been staged for Gradle.
set -euo pipefail
cd "$(dirname "$0")/.."
artifacts=$(cargo metadata --format-version 1 --no-deps --locked | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
for profile in debug release debug; do
  ./scripts/build-android-libs.sh "--$profile"
  for abi in arm64-v8a x86_64; do
    case "$abi" in
      arm64-v8a) target=aarch64-linux-android ;;
      x86_64) target=x86_64-linux-android ;;
    esac
    cmp "$artifacts/abi-$abi/$target/$profile/libyadori_ffi.so" \
      "android/core-bridge/src/main/jniLibs/$abi/libyadori_ffi.so"
  done
done
