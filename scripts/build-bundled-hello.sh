#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/yadori-hello-asset.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
cargo build --locked --release --target wasm32-wasip2 -p hello \
  --target-dir "$TARGET_DIR/wasm-plugins"
cargo build --locked -p yadori-cli

"$TARGET_DIR/debug/yadori" keygen "$TMP/sample-hello.key"
mkdir -p "$ROOT/android/app/src/main/assets/plugins" "$ROOT/ios/YadoriApp/Resources"
"$TARGET_DIR/debug/yadori" plugin pack "$ROOT/plugins/hello" \
  --wasm "$TARGET_DIR/wasm-plugins/wasm32-wasip2/release/hello.wasm" \
  --key "$TMP/sample-hello.key" \
  --out "$ROOT/android/app/src/main/assets/plugins/hello.yadori"
cp "$ROOT/android/app/src/main/assets/plugins/hello.yadori" "$ROOT/ios/YadoriApp/Resources/hello.yadori"
echo "Built android/app/src/main/assets/plugins/hello.yadori and ios/YadoriApp/Resources/hello.yadori"
