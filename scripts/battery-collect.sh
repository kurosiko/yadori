#!/usr/bin/env bash
set -euo pipefail

PKG="io.github.kurosiko.yadori"

usage() {
  cat <<'EOF'
Usage:
  scripts/battery-collect.sh start <output_dir>
  scripts/battery-collect.sh finish <output_dir> [--bugreport]

Collects anonymized Battery Historian inputs over ADB (`adb -d`) without
recording the device serial number or app payloads.
EOF
}

if [[ $# -lt 1 ]]; then
  usage >&2
  exit 2
fi

CMD="$1"
case "$CMD" in
  -h|--help)
    usage
    exit 0
    ;;
  start|finish)
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac

if [[ $# -lt 2 ]]; then
  usage >&2
  exit 2
fi

OUT_DIR="$2"
shift 2
WITH_BUGREPORT=false
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bugreport)
      WITH_BUGREPORT=true
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
  shift
done

ADB=(adb -d)
mkdir -p "$OUT_DIR"

read_battery_level() {
  "${ADB[@]}" shell dumpsys battery | awk -F': ' '/^\s*level:/{gsub(/\r/,"",$2); print $2; exit}'
}

if [[ "$CMD" == "start" ]]; then
  "${ADB[@]}" shell dumpsys batterystats --reset >/dev/null
  level="$(read_battery_level)"
  ts="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  sdk="$("${ADB[@]}" shell getprop ro.build.version.sdk | tr -d '\r')"
  model="$("${ADB[@]}" shell getprop ro.product.model | tr -d '\r')"
  cat >"$OUT_DIR/start.env" <<EOF
START_UTC=${ts}
START_LEVEL=${level}
ANDROID_SDK=${sdk}
DEVICE_MODEL=${model}
EOF
  echo "battery collection started: start_utc=${ts} start_level=${level}% sdk=${sdk}"
  exit 0
fi

# finish
if [[ ! -f "$OUT_DIR/start.env" ]]; then
  echo "Missing $OUT_DIR/start.env; run 'start' first." >&2
  exit 1
fi
# shellcheck disable=SC1090
source "$OUT_DIR/start.env"
end_level="$(read_battery_level)"
end_ts="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
delta=$(( START_LEVEL - end_level ))

"${ADB[@]}" shell dumpsys batterystats --checkin >"$OUT_DIR/batterystats-checkin.txt"
"${ADB[@]}" shell dumpsys batterystats "$PKG" >"$OUT_DIR/batterystats-yadori.txt"

if [[ "$WITH_BUGREPORT" == "true" ]]; then
  "${ADB[@]}" bugreport "$OUT_DIR/bugreport.zip"
fi

cat >"$OUT_DIR/summary.txt" <<EOF
start_utc=${START_UTC}
end_utc=${end_ts}
android_sdk=${ANDROID_SDK}
device_model=${DEVICE_MODEL}
start_level_pct=${START_LEVEL}
end_level_pct=${end_level}
delta_pct=${delta}
package=${PKG}
EOF

echo "battery collection finished: delta=${delta}% (${START_LEVEL}% -> ${end_level}%)"
cat "$OUT_DIR/summary.txt"
