#!/usr/bin/env bash
# Linux run of voice input in the chat window and the overlay: a WAV file stands
# in for the microphone and stt_server.py for the speech service.
#   cargo build -p assistant-app && tools/voice-smoke/desktop-linux.sh speech.wav /tmp/voice-shots
set -euo pipefail
WAV=$(realpath "$1"); OUT=${2:-/tmp/voice-shots}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
TMPH=$(mktemp -d); mkdir -p "$OUT" "$TMPH/.config/WinAssist"
echo '{"provider":{"kind":"custom","base_url":"http://127.0.0.1:18090/v1","model":"scripted-test-model","reasoning":"off"},"voice":{"service":"deepseek","base_url":"http://127.0.0.1:18091/v1"}}' \
  > "$TMPH/.config/WinAssist/config.json"
python3 "$ROOT/tools/ui-smoke/mock_model.py" & M=$!
python3 "$ROOT/tools/voice-smoke/stt_server.py" --save "$OUT" > "$OUT/stt.log" & S=$!
Xvfb :78 -screen 0 1280x900x24 2>/dev/null & XV=$!
trap 'kill $M $S $XV ${A:-} 2>/dev/null || true' EXIT
sleep 1
export DISPLAY=:78 HOME=$TMPH XDG_CONFIG_HOME=$TMPH/.config WINASSIST_SCREEN_MOCK=1 WINASSIST_MIC_WAV=$WAV \
  WINASSIST_CUSTOM_API_KEY=x WINASSIST_DEEPSEEK_API_KEY=x
shot() { import -window root "$OUT/$1.png"; }
"$ROOT/target/debug/winassist" & A=$!
sleep 4
W=$(xdotool search --name WinAssist | tail -1)
eval "$(xdotool getwindowgeometry --shell "$W")"
shot desktop-0-idle
xdotool mousemove $((X + WIDTH - 108)) $((Y + HEIGHT - 38)) click 1; sleep 1.6; shot desktop-1-listening
sleep 5; shot desktop-2-sent
kill $A; wait $A 2>/dev/null || true
WINASSIST_SUMMON_AFTER=2 "$ROOT/target/debug/winassist" & A=$!
sleep 4
shot overlay-0-idle
# The overlay opens at the top left; the microphone is right of the text box.
xdotool mousemove "${MIC_X:-456}" 34 click 1; sleep 1.6; shot overlay-1-listening
sleep 6; shot overlay-2-sent
cat "$OUT/stt.log"; grep voice "$TMPH/.config/WinAssist/winassist.log" || true
[ "$(grep -c HEARD "$OUT/stt.log")" = 2 ] || { echo "expected 2 recordings"; exit 1; }
