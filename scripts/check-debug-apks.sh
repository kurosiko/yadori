#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
for flavor in github play; do
  apk="android/app/build/outputs/apk/$flavor/debug/app-$flavor-debug.apk"
  for abi in arm64-v8a x86_64; do
    unzip -tq "$apk" "lib/$abi/libyadori_ffi.so"
    unzip -tq "$apk" "lib/$abi/libjnidispatch.so"
  done
done
