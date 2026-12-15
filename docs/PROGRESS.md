# Progress log

## 2026-12-16 · Sky: on-screen assistant, S0–S7 (PR #1)

**Built** ([features/sky.md](features/sky.md), plan in [plans/sky.md](plans/sky.md))
- New crate `assistant-screen`: UI Automation backend on a dedicated thread,
  window outline with generation-checked refs, screenshots with set-of-marks,
  SendInput pixel fallback, clipboard save/restore, highlight, risk classifier,
  redaction, quick actions; 18 screen tools.
- Core: multimodal messages (DeepSeek/OpenAI `image_url`, Claude image blocks,
  image hoisting for providers without tool-result images, history pruning),
  `TurnContext`, tool filter, `supports_images` per provider.
- App: Ctrl+Alt+Space overlay with context chips, quick actions, Replace /
  Insert below / Copy / Undo, agent mode with inline approvals and "Allow for
  this task", Ctrl+Alt+Esc stop, "Open in chat", settings section.

**Verified**
- Linux: 112 unit + integration tests (risk table, outline goldens, provider
  JSON, agent-on-mock scenarios incl. prompt injection and password refusal);
  clippy clean on Linux and `x86_64-pc-windows-gnu` with Rust 1.100.
- Linux GUI run (`tools/ui-smoke/overlay-linux.sh`, Xvfb): overlay, Fix
  grammar, Replace, agent toggles a switch, approval for "Delete all", Esc
  denies and stops. Screenshots in `docs/screenshots/sky/`.
- Windows CI (windows-latest): tests incl. UIA thread hang/panic recovery;
  `screen_probe` reads Notepad's window, selection, outline (27 nodes, ~40 ms)
  and screenshot; Ctrl+Alt+Space opens the overlay over Notepad with the
  selection; Fix grammar → Replace rewrote Notepad's text, read back with
  `WM_GETTEXT` (all 6 overlay checks pass).

**Not verified yet**: real apps beyond Notepad, mixed-DPI monitors, live
vision models; see the manual list in [TESTING-ON-WINDOWS.md](TESTING-ON-WINDOWS.md#on-screen-assistant-sky).

## 2026-12-15 · Week 2: settings tools (PR #2)

**Built**
- 18 new tools (36 total): `personalization_get`, `wallpaper_set`, `theme_set`,
  `accent_color_set`, `taskbar_set`, `volume_get`/`volume_set`,
  `brightness_get`/`brightness_set`, `wifi_list`/`wifi_connect`/`wifi_disconnect`,
  `bluetooth_list`/`bluetooth_pair`/`bluetooth_unpair`, `radio_set`,
  `settings_open` (28 ms-settings pages). See [features/settings.md](features/settings.md).
- `windows` crate bumped to 0.101 (same version as the Sky branch).
- Secrets (Wi-Fi passwords, PINs) redacted from tool cards and approval prompts.
- `examples/tool.rs`: run one tool from the command line (used by CI).
- Settings smoke script with registry-verified checks; UI smoke extended with
  dark mode and a "Wi-Fi off" approval.

**Verified on `windows-latest` (CI run 49658728571, real exe)**
- All 18 settings checks pass: dark mode, accent colour, wallpaper, taskbar
  alignment/task view/auto-hide, toggle back to light, `settings_open`, and
  rejection of a bad colour, out-of-range volume and a wallpaper outside the
  allowed folders. Registry values checked after each change.
- Hardware tools return clean errors on the VM (no audio device, no DDC/CI or
  WMI brightness, WLAN service off, no Bluetooth radio). They still need a test
  on a real PC; see [TESTING-ON-WINDOWS.md](TESTING-ON-WINDOWS.md).
- GUI: "Switch to dark mode" ran without a prompt; "Turn Wi-Fi off" asked for
  approval (Dangerous).
- Unit tests, fmt and clippy (`-D warnings`, Rust 1.100) pass on Windows MSVC
  and Linux.

![Settings changed by the tools](images/week2/01-dark-accent-wallpaper-taskbar.png)
![Wi-Fi off approval](images/week2/07-wifi-off-approval.png)

## 2026-12-15 · Week 1 (built in a Linux cloud environment)

**Done**
- Workspace: `assistant-core`, `assistant-tools`, `assistant-app`.
- Provider layer: DeepSeek (default `deepseek-flash`, thinking off), OpenAI,
  Anthropic Claude, custom OpenAI-compatible. Handles DeepSeek
  `reasoning_content` replay and Claude thinking-block replay.
- Typed tool registry with generated schemas; assess-then-invoke; three risk
  levels; approval policy; per-tool enable/disable.
- 18 tools: files ×7, processes ×3, alarms ×3, Task Scheduler ×4, system ×1.
- Agent loop with step limit, error recovery, cancellation repair.
- Desktop app: chat, tool-call cards, approval modal, alarm pop-up with snooze,
  settings (provider/model/reasoning/key/safety/folders), tray, Credential
  Manager key storage, toasts.
- Headless CLI example for quick prompt testing.
- CI workflow for `windows-latest` + Linux cross-build.

**Verified here**
- 33 unit tests pass on Linux (providers' wire formats, agent loop, approvals,
  sandbox, file ops, alarms, task XML, schtasks parsing).
- `cargo clippy` clean for Linux and `x86_64-pc-windows-gnu`.
- Windows release exe builds (`winassist.exe`, ~13 MB).
- End-to-end: CLI and GUI driven against a mock OpenAI-compatible server:
  reminder set without a prompt, delete asked for approval and was denied, file
  kept (screenshots in `docs/images/`).

**Not verified yet (needs Windows or a real key)**
- Anything that calls Windows APIs at runtime: ShellExecuteEx, Credential
  Manager, toasts, tray, schtasks, Recycle Bin. Wine in the container was broken,
  so Windows test binaries were compiled but not run.
- Live calls to DeepSeek/OpenAI/Claude (no keys in the cloud environment).
- See [TESTING-ON-WINDOWS.md](TESTING-ON-WINDOWS.md).

**Next**
- Push to a GitHub repo so the Windows CI job runs.
- Week 2: settings tools + hotkey overlay (first Sky-style slice).
