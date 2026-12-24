#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/yadori-e2e.XXXXXX")"
PIDS=()

cleanup() {
  local status=$?
  set +e
  if [ "$status" -ne 0 ]; then
    for log in "$TMP"/relay-*.log "$TMP"/host-*.log; do
      if [ -f "$log" ]; then
        echo "=== $log ===" >&2
        tail -n 60 "$log" >&2
      fi
    done
  fi
  for pid in "${PIDS[@]:-}"; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  rm -rf "$TMP"
}
trap cleanup EXIT

wait_for_url() {
  local url="$1"
  for _ in $(seq 1 80); do
    if curl -fsS "$url" >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.25
  done
  echo "Timed out waiting for $url" >&2
  return 1
}

wait_for_admin() {
  local url="$1"
  local token="$2"
  for _ in $(seq 1 80); do
    if curl -fsS -H "Authorization: Bearer $token" "$url" >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.25
  done
  echo "Timed out waiting for admin endpoint $url" >&2
  return 1
}

free_port() {
  node -e '
    const net = require("node:net");
    const s = net.createServer();
    s.listen(0, "127.0.0.1", () => { console.log(s.address().port); s.close(); });
  '
}

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

echo "[e2e] Building hello, echo-http, evil-loop wasm components..."
cargo build --locked --release --target wasm32-wasip2 \
  -p hello -p echo-http -p evil-loop \
  --target-dir "$TARGET_DIR/wasm-plugins"

echo "[e2e] Building yadori CLI and yadori-hostd..."
cargo build --locked -p yadori-cli -p yadori-hostd

CLI="$TARGET_DIR/debug/yadori"
HOSTD="$TARGET_DIR/debug/yadori-hostd"

echo "[e2e] Packing dev-signed .yadori fixtures..."
"$CLI" keygen "$TMP/dev.key"
"$CLI" plugin pack "$ROOT/plugins/hello" \
  --wasm "$TARGET_DIR/wasm-plugins/wasm32-wasip2/release/hello.wasm" \
  --key "$TMP/dev.key" \
  --out "$TMP/hello.yadori"
"$CLI" plugin pack "$ROOT/plugins/echo-http" \
  --wasm "$TARGET_DIR/wasm-plugins/wasm32-wasip2/release/echo_http.wasm" \
  --key "$TMP/dev.key" \
  --out "$TMP/echo-http.yadori"
mkdir -p "$TMP/evil-loop-pkg"
cat >"$TMP/evil-loop-pkg/manifest.json" <<'EOF'
{
  "schema_version": 1,
  "id": "evil_loop",
  "name": "Evil Loop",
  "version": "0.1.0",
  "description": "Infinite loop fixture for cancel E2E test",
  "runtime": {
    "kind": "wasm-component",
    "world": "yadori:plugin/plugin@0.1.0",
    "entrypoint": "plugin.wasm"
  },
  "permissions": {},
  "limits": {
    "timeout_ms": 15000
  },
  "tools": [
    {
      "name": "spin",
      "title": "Spin",
      "annotations": {
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
      },
      "default_policy": "allow"
    }
  ]
}
EOF
"$CLI" plugin pack "$TMP/evil-loop-pkg" \
  --wasm "$TARGET_DIR/wasm-plugins/wasm32-wasip2/release/evil_loop.wasm" \
  --key "$TMP/dev.key" \
  --out "$TMP/evil-loop.yadori"

RELAY_PORT="$(free_port)"
ADMIN_PORT="$(free_port)"
WAKE_PORT="$(free_port)"
ADMIN_TOKEN="e2e-admin-$(node -e 'console.log(require("node:crypto").randomBytes(12).toString("hex"))')"

echo "[e2e] Phase 1: Full flow with wake hook + frame recording (relay :$RELAY_PORT)"
(
  cd "$ROOT/relay"
  WRANGLER_SEND_METRICS=false npx --no-install wrangler dev --local --port "$RELAY_PORT" \
    --persist-to "$TMP/wrangler-1" \
    --var "WAKE_TIMEOUT_MS:2500" \
    --var "WAKE_WEBHOOK_URL:http://127.0.0.1:${WAKE_PORT}/wake" \
    >"$TMP/relay-1.log" 2>&1
) &
PIDS+=($!)
wait_for_url "http://127.0.0.1:${RELAY_PORT}/healthz"

"$HOSTD" \
  --data-dir "$TMP/host-1" \
  --relay "http://127.0.0.1:${RELAY_PORT}" \
  --plugin "$TMP/hello.yadori" \
  --allow-unsigned \
  --auto-approve \
  --auto-approve-consent \
  --ask-timeout-secs 1 \
  --wake-hook "127.0.0.1:${WAKE_PORT}" \
  --admin-http "127.0.0.1:${ADMIN_PORT}" \
  --token "$ADMIN_TOKEN" \
  --record-frames "$TMP/frames.jsonl" \
  >"$TMP/host-1.log" 2>&1 &
HOSTD_PID=$!
PIDS+=("$HOSTD_PID")
wait_for_admin "http://127.0.0.1:${ADMIN_PORT}/admin/status" "$ADMIN_TOKEN"

RELAY_URL="http://127.0.0.1:${RELAY_PORT}" \
ADMIN_URL="http://127.0.0.1:${ADMIN_PORT}" \
ADMIN_TOKEN="$ADMIN_TOKEN" \
ECHO_PKG="$TMP/echo-http.yadori" \
LOOP_PKG="$TMP/evil-loop.yadori" \
FRAMES_FILE="$TMP/frames.jsonl" \
E2E_MODE="full" \
node "$ROOT/e2e/run.mjs"

kill "$HOSTD_PID" 2>/dev/null || true
wait "$HOSTD_PID" 2>/dev/null || true
kill "${PIDS[0]}" 2>/dev/null || true
wait "${PIDS[0]}" 2>/dev/null || true
PIDS=()

echo "[e2e] Phase 2: Offline timeout (no wake hook) + revoked grant device-enforcement (relay check disabled)"
RELAY2_PORT="$(free_port)"
ADMIN2_PORT="$(free_port)"
(
  cd "$ROOT/relay"
  WRANGLER_SEND_METRICS=false npx --no-install wrangler dev --local --port "$RELAY2_PORT" \
    --persist-to "$TMP/wrangler-2" \
    --var "WAKE_TIMEOUT_MS:1500" \
    --var "FCM_MOCK_MODE:true" \
    --var "UNSAFE_DISABLE_RELAY_GRANT_CHECK:true" \
    >"$TMP/relay-2.log" 2>&1
) &
PIDS+=($!)
wait_for_url "http://127.0.0.1:${RELAY2_PORT}/healthz"

"$HOSTD" \
  --data-dir "$TMP/host-2" \
  --relay "http://127.0.0.1:${RELAY2_PORT}" \
  --plugin "$TMP/hello.yadori" \
  --allow-unsigned \
  --auto-approve \
  --auto-approve-consent \
  --admin-http "127.0.0.1:${ADMIN2_PORT}" \
  --token "$ADMIN_TOKEN" \
  >"$TMP/host-2.log" 2>&1 &
PIDS+=($!)
wait_for_admin "http://127.0.0.1:${ADMIN2_PORT}/admin/status" "$ADMIN_TOKEN"

RELAY_URL="http://127.0.0.1:${RELAY2_PORT}" \
ADMIN_URL="http://127.0.0.1:${ADMIN2_PORT}" \
ADMIN_TOKEN="$ADMIN_TOKEN" \
E2E_MODE="revoked-bypass" \
node "$ROOT/e2e/run.mjs"

RELAY_URL="http://127.0.0.1:${RELAY2_PORT}" \
ADMIN_URL="http://127.0.0.1:${ADMIN2_PORT}" \
ADMIN_TOKEN="$ADMIN_TOKEN" \
E2E_MODE="offline" \
node "$ROOT/e2e/run.mjs"

echo "[e2e] All M2 end-to-end scenarios PASSED."
