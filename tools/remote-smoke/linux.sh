#!/usr/bin/env bash
# Phone control on Linux: gestures against the demo server, then a whole task,
# an approval and Sky against the real app with the pretend mail window.
# Needs Xvfb, python3, node with playwright.
#   cargo build -p assistant-app && cargo build -p assistant-remote --example demo
#   tools/remote-smoke/linux.sh /tmp/phone-control
set -euo pipefail
OUT=${1:-/tmp/phone-control}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
T=$(mktemp -d); mkdir -p "$OUT" "$T/.config/WinAssist"
PIDS=(); trap 'kill "${PIDS[@]}" 2>/dev/null || true' EXIT
"$ROOT/target/debug/examples/demo" 18702 > "$T/demo.log" 2>&1 & PIDS+=($!)
for _ in $(seq 30); do grep -q PAIR_URL "$T/demo.log" && break; sleep 0.3; done
node "$ROOT/tools/remote-smoke/gestures.cjs" "$(grep PAIR_URL "$T/demo.log" | cut -d= -f2-)" "$T/demo.log" "$OUT"

echo '{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"},"remote":{"enabled":true,"transport":"lan","port":18767,"allow_control":true}}' > "$T/.config/WinAssist/config.json"
python3 "$ROOT/tools/ui-smoke/mock_model.py" & PIDS+=($!)
Xvfb :78 -screen 0 1280x900x24 2>/dev/null & PIDS+=($!)
sleep 1
env DISPLAY=:78 HOME="$T" XDG_CONFIG_HOME="$T/.config" WINASSIST_SCREEN_MOCK=1 WINASSIST_CUSTOM_API_KEY=x \
  WINASSIST_DEV_PAIR_LINK_FILE="$T/link" "$ROOT/target/debug/winassist" & PIDS+=($!)
for _ in $(seq 60); do [ -s "$T/link" ] && break; sleep 0.5; done
# The link names the LAN address, where browsers have no secure context; use localhost.
node "$ROOT/tools/remote-smoke/control.cjs" "$(sed -E 's#//[^/:]+:#//127.0.0.1:#' "$T/link")" "$OUT/app" || { tail -30 "$T/.config/WinAssist/winassist.log"; exit 1; }
