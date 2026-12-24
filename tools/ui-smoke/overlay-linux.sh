#!/usr/bin/env bash
# Linux run of the on-screen assistant against the mock screen backend
# (WINASSIST_SCREEN_MOCK=1: a scripted "Inbox - Mail" window with a selection).
# Needs Xvfb, xdotool, ImageMagick (import) and python3. Saves screenshots to $1.
#   cargo build -p assistant-app && tools/ui-smoke/overlay-linux.sh /tmp/sky-shots
set -euo pipefail
OUT=${1:-/tmp/sky-shots}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
TMPH=$(mktemp -d)
mkdir -p "$OUT" "$TMPH/.config/WinAssist"
echo '{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"}}' \
  > "$TMPH/.config/WinAssist/config.json"
python3 "$ROOT/tools/ui-smoke/mock_model.py" & M=$!
Xvfb :77 -screen 0 1280x900x24 2>/dev/null & X=$!
trap 'kill $M $X ${A:-} 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:77 HOME=$TMPH XDG_CONFIG_HOME=$TMPH/.config WINASSIST_SCREEN_MOCK=1 \
  WINASSIST_SUMMON_AFTER=3 WINASSIST_CUSTOM_API_KEY=x
"$ROOT/target/debug/winassist" & A=$!
sleep 5
shot() { import -window root "$OUT/$1.png"; }
OW=$(xdotool search --name WinAssist | tail -1)   # the overlay (newest window)
shot 01-overlay
xdotool mousemove 50 133 click 1; sleep 2; shot 02-fix-grammar      # Fix grammar
xdotool mousemove 60 421 click 1; sleep 2; shot 03-replaced          # Replace
xdotool windowfocus --sync "$OW"
xdotool mousemove 215 34 click 1; sleep 0.3
xdotool type --window "$OW" --delay 30 "turn on dark mode"
xdotool mousemove 100 471 click 1; sleep 0.3                         # Let it use the app
xdotool mousemove 526 34 click 1; sleep 4; shot 04-agent             # Send
xdotool mousemove 215 34 click 1; sleep 0.3
xdotool type --window "$OW" --delay 30 "clear the inbox"
xdotool key --window "$OW" Return; sleep 4; shot 05-approval         # Enter sends too
xdotool key --window "$OW" Escape; sleep 2; shot 06-denied
grep -E "sky\." "$TMPH/.config/WinAssist/winassist.log" || true
