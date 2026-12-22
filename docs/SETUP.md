# Setup

## Run on Windows (recommended)

1. Install Rust: <https://rustup.rs> (MSVC toolchain, the default).
2. Build and run:
   ```powershell
   cargo run --release -p assistant-app
   ```
   The exe is `target\release\winassist.exe`. Release builds have no console
   window; debug builds keep one for logs.
3. Settings opens on first launch. Pick a provider, paste your key, **Save key**,
   then **Save settings**.
   * DeepSeek key: <https://platform.deepseek.com/api_keys>
   * OpenAI and Anthropic keys come from their consoles.
   * Custom: any OpenAI-compatible URL, e.g. Ollama `http://localhost:11434/v1`
     (no key needed).

WinAssist lives in the tray. Closing the window hides it; use the tray menu
**Quit** to exit.

## Files it creates

| Path | Contents |
|---|---|
| `%APPDATA%\WinAssist\config.json` | settings (no secrets) |
| `%APPDATA%\WinAssist\alarms.json` | alarms and reminders |
| `%APPDATA%\WinAssist\winassist.log` | log (`WINASSIST_LOG=debug` for more) |
| Credential Manager → Windows Credentials → `WinAssist/<provider>` | API keys |
| Task Scheduler → `\WinAssist\` | scheduled jobs you asked for |

## Environment variables

| Variable | Effect |
|---|---|
| `WINASSIST_DEEPSEEK_API_KEY`, `WINASSIST_OPENAI_API_KEY`, `WINASSIST_ANTHROPIC_API_KEY`, `WINASSIST_CUSTOM_API_KEY` | override the stored key |
| `WINASSIST_SPEECH_GROQ_API_KEY`, `WINASSIST_SPEECH_CUSTOM_API_KEY` | speech-only keys (DeepSeek and OpenAI reuse the chat key) |
| `WINASSIST_MIC_WAV` | testing: play this WAV instead of opening the microphone |
| `WINASSIST_LOG` | log filter, e.g. `debug` or `assistant_core=trace` |

## Headless CLI (no GUI)

Useful for trying prompts quickly on any OS:

```bash
WINASSIST_DEEPSEEK_API_KEY=sk-... cargo run -p assistant-tools --example cli
# other providers:
WINASSIST_PROVIDER=anthropic WINASSIST_ANTHROPIC_API_KEY=... cargo run -p assistant-tools --example cli
```
Risky actions are confirmed with y/N on stdin.

## Develop from Linux (how week 1 was built)

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt-get install mingw-w64
cargo test --workspace                                   # runs everywhere
cargo clippy --workspace --target x86_64-pc-windows-gnu  # checks the Windows code paths
cargo build --release --target x86_64-pc-windows-gnu -p assistant-app
# → target/x86_64-pc-windows-gnu/release/winassist.exe
```

The app also runs on Linux for UI work (no tray, keys kept in memory only,
Task Scheduler tools report "unsupported").

## CI

`.github/workflows/ci.yml` runs fmt, clippy (`-D warnings`), tests and a release
build on `windows-latest`, uploads `winassist.exe` as an artifact, and
cross-builds from Ubuntu.
