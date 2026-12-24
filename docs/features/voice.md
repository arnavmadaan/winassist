# Feature: voice input

Say it instead of typing it: in the chat window, over any app, or on the phone.

| Where | How |
|---|---|
| Any app | **Ctrl+Alt+V**, speak, pause. The on-screen assistant opens and acts. Press again to finish early. |
| Chat window, on-screen assistant | Click the microphone, speak, pause. Esc cancels. |
| Phone | Tap the microphone in the blue bar. |

Recording stops by itself 1.3 s after you stop talking (or after 8 s if you
say nothing). The text is then sent at once. Turn off **Send as soon as I stop
talking** in **Settings → Voice** to check it first. If the box already has
text, the spoken words are added and nothing is sent. Risky actions still ask
for approval by click or tap.

## Speech service (your own key)

| Service | Endpoint | Model | Key | Price per hour of audio (Dec 2026) |
|---|---|---|---|---|
| DeepSeek | `/v1/tools/asr` | none | same as chat | $0.116 ($0.058 while discounted) |
| OpenAI | `/v1/audio/transcriptions` | `gpt-transcribe` | same as chat | see OpenAI's pricing page |
| Groq | `/openai/v1/audio/transcriptions` | `whisper-large-v3-turbo` | separate | $0.04, 10 s minimum per request |
| Custom | `<address>/audio/transcriptions` | yours | optional | local Whisper servers work |

**Automatic** (default) uses the chat provider when it can transcribe, else
the first saved key of DeepSeek, OpenAI and Groq. Claude has no transcription
API, so Claude users need one of the others. Sources:
[DeepSeek](https://api-docs.deepseek.com/guides/asr),
[OpenAI](https://developers.openai.com/api/docs/guides/speech-to-text),
[Groq](https://console.groq.com/docs/speech-to-text).

## How it works

```
PC microphone (cpal/WASAPI) ─┐
                             ├─▶ 16 kHz mono ─▶ end-of-speech ─▶ WAV ─▶ speech service ─▶ text ─▶ chat / overlay
phone (AudioWorklet) ─ E2E ──┘
```

* `assistant-core/src/speech.rs`: settings, service choice, transcription
  client, WAV, resampler and `Endpointer` (loudness against a threshold that
  follows the background noise).
* `assistant-app/src/voice.rs`: microphone, state, button and level meter.
* `assistant-remote/web/voice.js`, `mic-worklet.js`: the phone side. It sends
  `PhoneMsg::Voice` (WAV); the PC answers `PcMsg::Transcript`. The key never
  leaves the PC. `attachVoice(button, textarea, submit)` adds voice to any box.
* In the overlay a prompt over selected text normally edits or explains that
  text. If the model finds it is really a command ("open Spotify"), it answers
  `act` and WinAssist runs it as an agent task. This helps typed prompts too.

## Limits

* One request is at most 115 s (DeepSeek's limit is 120 s).
* The Windows default microphone is used; there is no picker yet.
* The phone page needs https for the microphone, so voice works with **From
  anywhere** but not **Same Wi-Fi only**. The keyboard's own mic key works in both.
* No wake word: WinAssist never listens until you press something.
* The talk hotkey is part of the on-screen assistant; turning that off turns
  the hotkey off too.

## Testing

* Unit: service choice, wire format per service against a local socket, error
  messages, WAV parsing of junk and truncated files, resampling, end-of-speech
  with pauses, noise, clicks and silence, phone upload limits.
* `tools/voice-smoke/desktop-linux.sh`: chat and overlay on Linux, with
  `WINASSIST_MIC_WAV=<file>` as the microphone.
* `tools/voice-smoke/phone-voice.cjs`: the chat box and the live screen's task box on
  the phone page, with Chromium's fake microphone.
* `tools/voice-smoke/run.ps1` (Windows CI): Windows text-to-speech is played
  into a virtual sound card, recorded through WASAPI, transcribed by Whisper
  and acted on. It also checks the messages for a missing microphone and for one
  blocked in Windows' privacy settings. `tools/remote-smoke/run.ps1` does the
  same from the phone page over the Cloudflare tunnel, with "ask before every
  change" on, so the spoken command waits for a tap.
* Not covered: the live DeepSeek, OpenAI and Groq services (no key in CI) and
  a physical microphone.
