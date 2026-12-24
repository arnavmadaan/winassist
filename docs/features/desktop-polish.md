# Streaming, single instance, start at login and installer (week 4)

## Streaming replies
Replies appear word by word in the desktop chat, the Sky overlay and the
phone app.

- Providers ask for `stream: true` (OpenAI-compatible incl. DeepSeek, and
  Anthropic). `assistant-core/src/llm/sse.rs` parses Server-Sent Events and
  re-assembles them into the same JSON a non-streaming call returns, so the
  existing response parser, tool-call handling and usage accounting are
  unchanged. Tool-call arguments, Anthropic `thinking`/`signature` blocks and
  usage are all rebuilt from deltas.
- If a server ignores `stream` and answers with plain JSON, WinAssist reads it
  as before. Custom endpoints only get `stream_options.include_usage` when the
  provider is DeepSeek or OpenAI (others reject unknown options).
- The agent sends `AgentEvent::AssistantDelta(text)` per chunk and the final
  `AssistantText` when the turn ends. The desktop and overlay append deltas to
  the live bubble and replace it with the final text, so a reply is shown once.
  Phones get `assistant_delta` messages (not stored in history; the final
  `assistant` message is).

## Single instance
Starting WinAssist while it is already running brings the running window to
the front and exits. A named mutex (`Local\WinAssist.SingleInstance`) decides
who is first; the second process signals the auto-reset event
`Local\WinAssist.Show`, which the first waits on in a background thread. Both
are per-session (`Local\`), so two signed-in users each get their own copy.

## Start at login
Settings → General → *Start when I sign in* (also on the phone's WinAssist
tab). It writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WinAssist`
= `"…\winassist.exe" --background`. With `--background` the app starts hidden
in the tray. The registry is the source of truth: on start-up the setting is
read back from the Run key, so removing the entry in Task Manager → Startup
apps is reflected in Settings.

## Installer
`installer/winassist.iss` (Inno Setup 6) builds `WinAssist-Setup-<ver>.exe`:

- Per-user, no admin prompt: installs to `%LOCALAPPDATA%\Programs\WinAssist`.
- Start menu shortcut with AppUserModelID `WinAssist.WinAssist`, so toasts
  show *WinAssist* instead of *Windows PowerShell*.
- Optional tasks: *Start WinAssist when I sign in* (checked the first time) and
  a desktop shortcut.
- Closes a running WinAssist before upgrading/uninstalling; the uninstaller
  removes the Run entry. Settings, history and the API key (Credential
  Manager) are kept on uninstall.

Build it on Windows:

```powershell
cargo build --release -p assistant-app
iscc /DAppVersion=0.1.0 installer\winassist.iss   # → target\installer\
```

CI builds it on every run and uploads it as the `winassist-installer`
artifact. The installer is not code-signed yet, so SmartScreen will warn on
first run (see ROADMAP).
