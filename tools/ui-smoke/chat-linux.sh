#!/usr/bin/env bash
# Linux run of the main window against the scripted model: an empty chat, steps
# and answers, an approval, every Settings tab and an alarm (about 90 s).
#   cargo build -p assistant-app && tools/ui-smoke/chat-linux.sh /tmp/chat-shots light
set -euo pipefail
OUT=${1:-/tmp/chat-shots}; THEME=${2:-dark}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
H=$(mktemp -d)/you; mkdir -p "$OUT" "$H/.config/WinAssist" "$H/Documents" "$H/Downloads"
echo "rent budget" > "$H/Documents/budget-2026.txt"; echo "trip budget" > "$H/Documents/goa-trip.txt"
echo x > "$H/Downloads/old-installer.exe"
echo '{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"},"appearance":"'"$THEME"'"}' \
  > "$H/.config/WinAssist/config.json"
python3 "$ROOT/tools/ui-smoke/mock_model.py" & M=$!
Xvfb :79 -screen 0 700x800x24 2>/dev/null & X=$!
trap 'kill $M $X ${A:-} 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:79 HOME=$H XDG_CONFIG_HOME=$H/.config WINASSIST_CUSTOM_API_KEY=x
"$ROOT/target/debug/winassist" & A=$!
sleep 4
W=$(xdotool search --name WinAssist | tail -1)
xdotool windowfocus "$W"
shot() { import -window "$W" "$OUT/$1.png"; }
say() { xdotool type --window "$W" --delay 12 "$1"; xdotool key --window "$W" Return; sleep "$2"; }
shot 01-start
say "What's using the most memory right now?" 5
say "Which files in Documents mention budget?" 4
shot 02-chat
# The alarm rings when the minute changes: leave time for the pictures before it.
while S=$((10#$(date +%S))); [ $S -gt 25 ]; do sleep 1; done
say "Remind me in a minute to stretch" 4
say "Delete the old installer in Downloads" 4
shot 03-approval
xdotool key --window "$W" Escape; sleep 5
shot 04-denied
[ -f "$H/Downloads/old-installer.exe" ] || { echo "a denied delete happened"; exit 1; }
xdotool mousemove 526 25 click 1; sleep 1          # Settings
for t in 1-model 2-voice 3-safety 4-folders 5-phone 6-on-screen 7-general; do
  xdotool mousemove 60 $((20 + ${t%%-*} * 58)) click 1; sleep 0.6; shot "05-settings-$t"
done
xdotool key --window "$W" Escape; sleep $((63 - 10#$(date +%S)))
shot 06-alarm
