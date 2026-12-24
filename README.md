# WinAssist

**A fast, LLM-driven assistant for Windows, written in Rust.** Ask in plain
language and WinAssist acts through native Windows APIs: it saves, finds and
organises files, opens and ends apps, sets alarms and reminders, and creates
Task Scheduler jobs. Risky actions always ask you first.

Bring your own key: DeepSeek (default, fast and cheap), OpenAI, Anthropic
Claude, or any OpenAI-compatible endpoint (Ollama, LM Studio, OpenRouter).

| Chat | Approval for risky actions | Settings |
|---|---|---|
| ![chat](docs/images/chat.png) | ![confirm](docs/images/confirm-dialog.png) | ![settings](docs/images/settings.png) |

> Status: **week 4 of 4** (core assistant, Windows settings, phone access, on-screen assistant, streaming replies and an installer). Screenshots are from the Linux dev
> build driven by a mock model; see [docs/PROGRESS.md](docs/PROGRESS.md).

## What it can do (week 1)

| Area | Tools the model can call |
|---|---|
| Files | list, read, write/append, create folder, move/rename/copy, delete (to Recycle Bin), recursive search by name/content/date |
| Apps & processes | list processes (CPU/RAM), open apps/files/URLs, end processes |
| Alarms & reminders | set (once/daily/weekdays/weekly), list, cancel, snooze; toast + in-app pop-up |
| Task Scheduler | create (once/daily/weekly/at logon), list, delete, run now — sandboxed to a `\WinAssist\` folder |
| Look & feel (week 2) | wallpaper, light/dark mode, accent colour, taskbar (auto-hide, alignment, search, buttons) |
| Sound & screen (week 2) | volume/mute, brightness (laptop panel + DDC/CI monitors) |
| Phone access (week 3) | pair by QR, chat and approve from anywhere (end-to-end encrypted over a Cloudflare tunnel), live screen, [operating any app from the phone](docs/features/phone-control.md) (by asking, by touch, or with Sky), and a Settings screen to change Windows and WinAssist settings from the phone |
| Wi-Fi & Bluetooth (week 2) | list/connect/disconnect Wi-Fi, list/pair/unpair Bluetooth devices, radios on/off, open any Settings page |
| Voice | **Ctrl+Alt+V** in any app, or the microphone button in the chat and on the phone: speak, pause, done. Uses your DeepSeek, OpenAI or Groq key. See [docs/features/voice.md](docs/features/voice.md) |
| System | OS, uptime, memory, standard folders |
| On-screen assistant ("Sky") | **Ctrl+Alt+W** in any app: rewrite/translate/fix the selected text and replace it in place, ask about the window, or let the agent click, type, drag and draw through UI Automation and the real mouse (from the main chat too), with approvals for anything consequential. See [docs/features/sky.md](docs/features/sky.md) |

![On-screen assistant over Notepad on Windows](docs/screenshots/sky/windows-overlay.png)

Replies stream in word by word, WinAssist runs as a single tray instance,
can start quietly when you sign in, and ships as a per-user installer (no
admin rights). See [docs/features/desktop-polish.md](docs/features/desktop-polish.md)
and [docs/ROADMAP.md](docs/ROADMAP.md).

## Quick start

Get `WinAssist-Setup-<version>.exe` from
[Releases](https://github.com/arnavmadaan/winassist/releases) and run it. If
nothing is published there yet, build from source:

```powershell
# Windows, with Rust installed (https://rustup.rs)
git clone https://github.com/arnavmadaan/winassist; cd winassist
cargo run --release -p assistant-app
```

On first launch Settings opens: paste a DeepSeek key (stored in Windows
Credential Manager, never on disk in plain text) and start chatting. Full
instructions, cross-compiling from Linux, and the headless CLI are in
[docs/SETUP.md](docs/SETUP.md).

## Design in one picture

```
 egui chat window + tray ──commands──▶ worker (tokio) ──▶ Agent loop ──▶ LLM provider (DeepSeek/OpenAI/Claude)
        ▲     │ approve/deny                                 │
        └─────┴──────────── events ◀─────────────────────────┤ tool calls
                                                              ▼
                                   Typed tool registry ─▶ policy (risk + approval) ─▶ Windows APIs
```

* **Typed tools**: each tool's argument struct derives `serde` + `schemars`, so
  the JSON Schema the model sees and the validation of what it sends back come
  from one Rust type.
* **Every call is assessed before it runs**: `Safe` / `Normal` / `Dangerous`.
  Dangerous calls (delete, overwrite, kill, run with arguments, scheduled tasks)
  need your click.
* **Sandboxed**: file tools only touch folders you allow; scheduled-task tools
  only touch their own folder; system processes can't be killed.

Read more: [Architecture](docs/ARCHITECTURE.md) · [Decisions](docs/DECISIONS.md) ·
[Security](docs/SECURITY.md) · [Features](docs/features/) · [Research](docs/research/)

## Repository layout

```
crates/
  assistant-core/    provider-neutral LLM layer, tool registry, policy, agent loop, config (no OS code)
  assistant-tools/   tools: files, processes, alarms, Task Scheduler, system info, settings, Wi-Fi, Bluetooth (+ examples/cli.rs, examples/tool.rs)
  assistant-remote/  phone remote: pairing, NaCl-encrypted WebSocket, embedded PWA, screen streaming, tunnels
  assistant-screen/  on-screen assistant: reads and controls app windows
  assistant-update/  signed update feed and the release signing tool
  assistant-app/     the Windows app: egui window, tray, Credential Manager, toasts
docs/                architecture, decisions, setup, security, per-feature docs, progress log
```

## Privacy and code signing

[PRIVACY.md](PRIVACY.md) lists everything WinAssist connects to and how to turn
it off. Releases are built by GitHub Actions from this repository; how to check
a download, and who can approve a signed release, is in the
[code signing policy](docs/CODE-SIGNING-POLICY.md).

## License

[MIT](LICENSE)
