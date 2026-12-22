# Architecture

WinAssist is a Cargo workspace with three crates. The split keeps everything
that can be tested anywhere (LLM wire formats, agent loop, policy, path
sandbox) away from code that only runs on Windows.

```
assistant-app  ──depends on──▶  assistant-tools  ──depends on──▶  assistant-core
(Windows UI, tray,              (files, processes, alarms,        (LLM providers, tool registry,
 secrets, toasts)                Task Scheduler, system)           policy, agent loop, config)
```

## assistant-core

| Module | Responsibility |
|---|---|
| `llm` | Provider-neutral `Message`/`ToolCall`/`ToolSpec` types and the `LlmProvider` trait. `OpenAiCompatProvider` serves DeepSeek, OpenAI and custom endpoints; `AnthropicProvider` speaks the Claude Messages API. `MockProvider` scripts responses for tests. |
| `tools` | `TypedTool` (what tool authors implement), the object-safe `Tool` trait, and `ToolRegistry`. `tools::paths` resolves folder aliases and enforces the folder sandbox. |
| `policy` | `Risk` (`Safe < Normal < Dangerous`) and `ConfirmMode`. Decides whether a call needs approval. |
| `agent` | The loop: model → tool calls → assess → (approve) → run → results → model. Emits `AgentEvent`s; asks a `Confirmer`. |
| `config` | `Config` persisted to `%APPDATA%\WinAssist\config.json` (no secrets). |

### Provider-specific state ("replay")

Some providers require their own output to be sent back verbatim:

* **DeepSeek thinking mode + tools**: `reasoning_content` must be passed back
  on later requests or the API returns HTTP 400.
* **Claude**: `thinking` blocks must be passed back unchanged.

Each assistant `Message` can carry a `Replay { provider, data }`. A provider only
replays data it produced itself, so switching provider mid-conversation is safe.

### The agent loop

```
user text ─▶ history += user("[Local time: …]\n" + text)
loop (max 16 steps):
    response = provider.chat(history, enabled tool specs)
    history += response.message
    if no tool calls: done
    for each call:
        tool = registry[name]           (unknown/disabled → error result)
        a = tool.assess(args)           (validation + risk + one-line summary; no side effects)
        if policy.needs_confirmation(a.risk) and !confirmer.confirm(a): result = "denied"
        else result = tool.invoke(args) (clipped to 24 KB)
        history += tool_result(call.id, result)
```

* The current time goes into each user message, not the system prompt, so the
  system prompt stays byte-identical and providers can cache it.
* `repair_history` adds "cancelled" results for calls left dangling when the
  user presses Stop, because every provider rejects unanswered tool calls.
* Tool errors go back to the model as `{"error": …}` so it can recover.

## assistant-tools

Each module exposes `register(&mut ToolRegistry)`. `default_registry()` wires
every tool. Windows-only code is behind `#[cfg(windows)]` with a portable
fallback (or a clear "unsupported" error) so the crate builds and tests on Linux.

| Module | Windows mechanism |
|---|---|
| `files` | `std::fs`, `walkdir`, `globset`; delete via the `trash` crate (Windows shell file operation → Recycle Bin) |
| `processes` | `sysinfo` (Toolhelp/NtQuery), `ShellExecuteExW` for opening, `TerminateProcess` via `sysinfo::Process::kill` |
| `alarms` | JSON store + in-process scheduler on tokio |
| `scheduler` | `schtasks.exe /Create /XML` with generated Task Scheduler 1.2 XML (UTF-16) |
| `system` | `sysinfo`, `dirs` (Known Folders) |
| `personalize` | HKCU registry (`Themes\Personalize`, `DWM`, `Explorer\Accent`, `Explorer\Advanced`), `SystemParametersInfoW`, `SHAppBarMessage`, `WM_SETTINGCHANGE` broadcast |
| `audio` | Core Audio `IMMDeviceEnumerator` / `IAudioEndpointVolume` (COM, MTA) |
| `display` | WMI `WmiMonitorBrightness(Methods)` via a hidden PowerShell call; DDC/CI via `dxva2` |
| `wifi` | Native Wifi `wlanapi` (scan, list, profile XML, connect/disconnect) |
| `bluetooth` | WinRT `Windows.Devices.Enumeration` association endpoints, custom pairing |
| `radios` | WinRT `Windows.Devices.Radios`; `ms-settings:` allowlist via `ShellExecuteExW` |
| `winutil` | Windows-only helpers: HKCU get/set, setting-change broadcast, `ComGuard`, hidden helper processes |

Blocking Windows calls (COM, WinRT `.join()`, WLAN) run inside
`tokio::task::spawn_blocking`, each initialising COM for that thread with
`ComGuard`. Every setter reads the old value first and returns it as
`previous`, so the model can undo. `examples/tool.rs` runs a single tool
without a model (used by CI).

## assistant-app

```
main thread (winit/egui)                 tokio runtime (2 workers)
┌────────────────────────────┐   Command  ┌──────────────────────────────┐
│ ui::App                    │──────────▶ │ worker::run                  │
│  transcript, composer      │  (mpsc)    │  owns history, builds Agent  │
│  confirm modal, alarm modal│            │  spawns one turn at a time   │
│  settings screen           │ ◀────────  │                              │
│ tray (tray-icon)           │  UiEvent   │ AlarmStore::run (scheduler)  │
└────────────────────────────┘ (std mpsc + └──────────────────────────────┘
                                request_repaint)
```

* `UiEvent::Confirm` carries a `oneshot::Sender<bool>`; the agent awaits it.
  The window is brought to the front, even from the tray.
* eframe 0.38 calls `App::logic` while the window is hidden, so alarms and
  approval requests are processed while WinAssist sits in the tray.
* Closing the window hides it to the tray (configurable); **Quit** in the tray
  menu exits.
* `secrets` stores API keys in Windows Credential Manager (`CredWriteW`).
* `notify` shows toasts via WinRT (`tauri-winrt-notification`).
* `theme` holds the look: the light and dark palettes, the bundled fonts and
  every shared control (buttons, switches, cards, dialogs). Screens live in
  `ui/chat.rs`, `ui/settings.rs` and `overlay.rs` and use only those controls.
  `markdown` draws replies. See [features/look.md](features/look.md).

## assistant-remote (week 3)

```
phone (PWA, tweetnacl) ⇄ tunnel ⇄ server (axum /ws) ⇄ Hub ⇄ app bridge ⇄ worker/agent
                                     │                 └─ Approvals (desktop + phones, first wins)
                                     └─ per-phone screen loop: ScreenSource → JPEG, InputSink
```

| Module | Role |
|---|---|
| `crypto` | NaCl box (X25519 + XSalsa20-Poly1305), `Session` with per-direction counters |
| `pairing` | paired devices (JSON), one-time tokens, server handshake, `client` side for tests |
| `protocol` | `PhoneMsg` / `PcMsg` JSON, mapping from `AgentEvent` (redacted, clipped) |
| `hub` | broadcast to phones, bounded replay history, shared `Approvals`, inbox |
| `server` | embedded web app with CSP, `/ws` sessions, handshake throttling, revocation checks |
| `tunnel` | Cloudflare quick tunnel (pinned, hash-checked `cloudflared`) or LAN address |
| `winscreen` | GDI capture of one monitor with cursor; phone input through `assistant-screen`'s `SendInput` code (Windows only) |

## Where future weeks plug in

* **Week 2 settings tools** (done): new modules in `assistant-tools`, see
  [features/settings.md](features/settings.md).
* **Week 3 phone access** (done): `assistant-remote` plus
  `assistant-app/src/remote.rs`; see [features/remote.md](features/remote.md).
  The agent and tools did not change: `UiSink` mirrors chat events to the
  `Hub`, and `HubConfirmer` sends each approval to the desktop dialog and all
  phones (first answer wins). `OverlayConfirmer` does the same for the overlay.
  Tasks sent from a phone get the screen tools (see below and
  [features/phone-control.md](features/phone-control.md)); `phone_sky.rs` serves
  the phone's Sky panel.
* **Sky (on-screen assistant)**: see the section below and
  [features/sky.md](features/sky.md).

## assistant-screen (Sky)

```
hotkey.rs (global-hotkey, WM_HOTKEY on the UI thread) ─ reads foreground HWND
   │ Hit::Summon{hwnd}                Hit::Stop ─▶ stop flag + OverlayStop
   ▼
overlay.rs (egui immediate viewport) ──Command::Overlay*──▶ worker.rs (Session::Overlay)
   ▲                                                        │ capture_context / quick::run /
   └──────────── UiEvent::Overlay / Confirm(Overlay) ────────┤ Agent + screen tools
                                                            ▼
                         Arc<dyn ScreenBackend>  (assistant-core::screen)
                           ├─ WinBackend (assistant-screen/src/win)
                           │    UiaThread: one COM/UIA thread, per-call timeouts,
                           │    replaced if an app hangs; refs → live UIElements
                           │    input.rs SendInput · clipboard.rs · capture.rs PrintWindow
                           │    highlight.rs topmost bars · foreground.rs HWND helpers
                           └─ MockBackend (fixtures; tests and WINASSIST_SCREEN_MOCK=1)
```

* Portable logic (outline, refs, risk, redact, marks, keys, prompt, quick,
  tools) is unit-tested on Linux; only `win/` is Windows-specific.
* `ToolContext` carries `screen` and a per-overlay `ScreenSession` (target
  window, consent, pixel policy, last screenshot for coordinate mapping).
* `Agent::run_turn_with` takes a `TurnContext` (screen context block + images);
  tool results can attach images (`__image`) and mark themselves prunable
  (`__prunable`); old screenshots/outlines are pruned from history.
* Chat and phone tasks use a session with `follow_foreground`: reading tools
  look at the window in front and make it the target, actions go to the window
  read last.
* `Agent.tool_filter` hides screen tools from the main chat unless enabled (or
  the task came from a phone that may control the PC), and
  hides `screen_screenshot` from text-only models.
