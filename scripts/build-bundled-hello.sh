#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/yadori-hello-asset.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

cargo build --locked --release --target wasm32-wasip2 -p hello \
  --target-dir "$ROOT/target/wasm-plugins"
cargo build --locked -p yadori-cli

"$ROOT/target/debug/yadori" keygen "$TMP/sample-hello.key"
mkdir -p "$ROOT/android/app/src/main/assets/plugins"
"$ROOT/target/debug/yadori" plugin pack "$ROOT/plugins/hello" \
  --wasm "$ROOT/target/wasm-plugins/wasm32-wasip2/release/hello.wasm" \
  --key "$TMP/sample-hello.key" \
  --out "$ROOT/android/app/src/main/assets/plugins/hello.yadori"
echo "Built android/app/src/main/assets/plugins/hello.yadori"
