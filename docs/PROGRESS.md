# Progress log

## 2026-12-24 · Mouse control from the main chat, new shortcut

**Done** (ADR-061, [features/sky.md](features/sky.md))
- The main chat operates apps by default. New `input_drag` and `input_move`;
  points can be percent, for models that can't see pictures.
- Mouse use is approved once per app and task. Raw clicks on risky controls are
  refused.
- The pop-up opens with Ctrl+Alt+W, and the main window says so when another app
  owns that. It moves to a corner while a task uses an app.
- Enter sends in the pop-up. It never had: only the arrow button did.
- `winassist.log` lists the tools a task used, by name only.
- Custom providers get pictures, with a retry without them if they are refused.
- Older settings change over once (`Config.version`).

**Not verified:** a real model; the steps are scripted in CI.

## 2026-12-24 · A wrong address no longer looks like endless work

- With text that isn't a web address as the model's Address, the request task
  crashed and the chat showed "Working" forever. The Address is now checked on
  save, on the PC and from the phone, and again before a request.
- Any other crash during a reply now ends it with an error, and crashes are
  written to `winassist.log`.
- "Think before answering" works with DeepInfra (Custom, address
  `https://api.deepinfra.com/v1/openai`), whose models think by default.
  Not tried with a real DeepInfra key.
- `paste.ps1` holds its keys for a moment, as a person does. With `SendKeys`,
  which releases them in the same instant, Ctrl was sometimes lost and the copy
  check failed. The copy itself was fine whenever Ctrl+C arrived.

## 2026-12-24 · Blocks with depth, and the new logo

**Done**
- The chat, approvals, alarms, Settings, pairing, the pop-up and the phone page
  keep the minimal layout and get boxy shapes, concrete, heavy type and depth:
  [features/look.md](features/look.md), ADR-060.
- Large type is slightly smaller. The approval question is worded more calmly,
  in lighter type on a softer orange. What needs approval is unchanged.
- New logo in the window, tray, .exe and phone page.

**Verified:** unit tests, and Linux runs of the chat (light and dark), first
start, pairing, pop-up, voice, and the phone page (chat, approvals, screen,
touch, settings, voice), in windows from 380 to 1280 px wide. All Windows
checks passed in CI.

**Not verified:** a real phone, Windows 10, high-contrast mode.

## 2026-12-24 · Paste works (0.2.0-beta.3)

- Nothing copied in another program could be pasted into WinAssist, and text
  copied in WinAssist (such as the phone address) reached no other program.
  eframe's `clipboard` feature was off, because the app switches off eframe's
  default features. `links` was off too, so web links did not open. Both are on.
- Every text box has a right-click menu with **Paste** (`theme::paste_menu`).
- `tools/ui-smoke/paste.ps1` checks it on Windows from a first start: Ctrl+V and
  right-click into the key box, Ctrl+V and Ctrl+C in the chat box.

## 2026-12-24 · Minimal redesign

**Done**
- New, simpler look for the chat, approvals, alarms, Settings, pairing, the
  pop-up and the phone page: [features/look.md](features/look.md), ADR-059.
  What the app does is unchanged.
- Settings has six tabs (folders moved to Safety, updates to General, token
  use to Model). Rare options are folded. The save bar shows only after a change.
- Messages that point to a setting use its new name.

**Verified:** unit tests, and Linux runs of the chat (light and dark), first
start, pairing, pop-up, voice, and the phone page (chat, approvals, screen,
touch, settings, voice), in windows from 380 to 1280 px wide. All Windows
checks passed in CI.

**Not verified:** a real phone, Windows 10, high-contrast mode.

## 2026-12-22 · Slow temporary addresses

- The QR code for a temporary address is shown only once the address works.
  Cloudflare took 10 to 12 minutes that day; WinAssist gave up waiting after
  two and showed a code that led nowhere. Settings now explains the wait.
- `demo -- <port> --tunnel` runs the demo server over a real quick tunnel.
- The Windows phone test falls back to Wi-Fi mode after two minutes and now
  prints a warning when it does, because that run says nothing about the tunnel.

## 2026-12-22 · Brutalist redesign

**Done**
- New look for the chat, approvals, alarms, Settings, pairing, the update bar,
  the pop-up and the phone page: [features/look.md](features/look.md), ADR-058.
  What the app does is unchanged.
- The pop-up is 500 high with content (was 460); its result buttons have a row
  of their own. Windows 11 no longer rounds its corners.

**Verified:** unit tests, and Linux runs of the chat (light and dark), pop-up,
voice and phone page, including 400 px wide and 1280 px wide windows. The
Windows checks run in CI.

**Not verified:** a real phone, Windows 10, high-contrast mode.

## 2026-12-22 · New look

**Built**
- One design for the chat, Settings, approvals, alarms, the on-screen
  assistant and the phone page, in light and dark. ADR-055..057, see
  [features/look.md](features/look.md).
- Settings is a screen with seven tabs. Replies show bold, lists and code.
- The pop-up starts compact and grows when there is something to show.

**Checks**: all unit tests; on Linux `tools/ui-smoke/chat-linux.sh` (new),
`overlay-linux.sh`, `tools/voice-smoke/desktop-linux.sh`, `phone-voice.cjs` and
`tools/remote-smoke/linux.sh`; the Windows UI smoke run with screenshots.

**Not verified**: a real phone, Windows 10, high-contrast mode.

## 2026-12-22 · Voice input

**Built**
- Speak instead of typing in the chat window, the on-screen assistant and the
  phone page, plus a talk hotkey (Ctrl+Alt+V) that works in any app. DeepSeek
  (same key as chat), OpenAI, Groq or a custom server. ADR-042..044, see
  [features/voice.md](features/voice.md).
- A prompt over selected text that is really a command now runs as an agent
  task instead of being answered as a question about the text.

**Fixed**
- The phone page could not send messages above roughly 100 KB: base64 encoding
  spread the whole array into one call. This also affected real photos sent as
  wallpaper.

**Verified on `windows-latest`** (`tools/voice-smoke/run.ps1`): speech played
into a virtual microphone, transcribed by Whisper, turned Windows dark from the
chat window and was heard by the on-screen assistant.

**Not verified:** live DeepSeek, OpenAI and Groq speech, a physical microphone.

## 2026-12-22 · Repository public: release trust

- Privacy policy (shown by the installer), code signing policy and a checklist
  for free signing through SignPath Foundation.
- Release installers get a GitHub build attestation; the release job uses
  pinned actions.
- Pull requests from forks no longer fail on pushing screenshots.

## 2026-12-22 · Operate the whole PC from the phone

**Built**
- Phone tasks can operate any app with Sky's screen reading and actions
  (ADR-037, 038), up to 40 steps, with approvals over the live screen.
- Direct control: gestures, zoom, shortcuts, sticky modifiers, monitor choice.
- Sky panel on the phone: selection, quick actions, replace/undo, app switcher.
- Overlay approvals reach phones; the PC stays awake during phone use.
- See [features/phone-control.md](features/phone-control.md).

**Fixed on the way**
- Touch drags were cancelled by the browser; double taps clicked four times;
  remote scrolling was inverted and had no gesture.
- Stop now also stops text that is being typed into an app; closing the
  overlay no longer stops a chat task's actions.
- Screen tools in the main chat failed while WinAssist's own window was in front.

**Checks**: `tools/remote-smoke/linux.sh` (gestures against the demo server, a
task, an approval and Sky against the real app with the pretend mail window) and
the "Phone access" step of the Windows UI smoke run (Notepad).

**Not verified**: a real phone, two real monitors, live models.

## 2026-12-22 · Release groundwork: permanent address, updates, signing

**Built**
- Permanent phone address: Tailscale Funnel (free) or a Cloudflare named tunnel
  (own domain), with step-by-step hints in Settings (ADR-045).
- Auto-update: signed feed, background download, *Restart to update* (ADR-046).
- Release workflow that prepares draft releases, pluggable code signing, icon
  and version details in the exe, MIT licence file (ADR-047). See
  [features/releases.md](features/releases.md).

**Fixed**
- The desktop Settings window didn't scroll, so at the default size the phone
  options and *Save settings* were out of reach.
- `cloudflared` could outlive a killed WinAssist; it now ends with it.

**Verified on `windows-latest`** (`tools/update-smoke/run.ps1`): signed 0.1.0
installed, an update signed with another key refused, then updated to 0.1.1 by
clicking *Restart to update*, with settings kept.

**Not verified:** permanent addresses with real Tailscale and Cloudflare
accounts.

## 2026-12-22 · Everything-works pass

**Fixed: model providers**
- OpenAI: moved to the Responses API; tools were rejected before (ADR-050).
- Claude: long screen tasks could fail once old screenshots were removed; older
  models rejected the thinking settings.
- All: retries for brief outages, readable errors, cut-off or dropped replies no
  longer count as finished (ADR-051), long replies no longer stop at 180 s.

**Fixed: tools and app**
- `app_open` finds Start menu and Store apps by name, and an unknown name
  returns an error instead of a dialog waiting on the PC (ADR-052).
- `files_move`: a file in use is no longer left in both places; a folder can't
  be copied into itself. `files_read` pages through long files and reads UTF-16.
  `files_list` sorts before cutting. Search skips online-only OneDrive files.
- Alarms ring until dismissed (ADR-053). A weekday alarm set on Friday evening
  no longer rings on Saturday.
- `schedule_create` rejects one-off times in the past.
- Wi-Fi: a wrong new password no longer deletes the saved network. With
  Location off on Windows 11 24H2+, listing explains the setting and saved
  networks still connect by name.
- Settings: an API key typed but not saved separately is saved with the rest.
  Enter in the middle of a message sends it without splitting it.
- A damaged `config.json` is kept as `config.json.broken`.

**Not verified:** a real API key with any provider; the Wi-Fi changes, alarm
sound and other hardware features on a real PC.

**Added: Bluetooth switching.** `bluetooth_connect` and `bluetooth_disconnect`
for paired headphones and speakers, in chat and on the phone's Settings screen
(ADR-054). Not tested with a real device: no test machine has Bluetooth.

## 2026-12-17 · Week 4: streaming, single instance, start at login, installer (PR #4)

**Built**
- Streaming replies for DeepSeek/OpenAI-compatible and Anthropic (SSE
  re-assembled into the normal response, ADR-033), shown live in the desktop
  chat, Sky overlay and phone app.
- Single instance: a second launch brings the running window forward and
  exits (ADR-034).
- Start at login: Settings and phone checkbox; HKCU Run with `--background`
  starts hidden in the tray (ADR-035).
- Per-user Inno Setup installer with Start menu shortcut, AppUserModelID for
  branded toasts, optional start-at-login task, clean uninstall (ADR-036).
  See [features/desktop-polish.md](features/desktop-polish.md).

**Checks**
- `cargo fmt`, clippy `-D warnings` on Linux and `x86_64-pc-windows-gnu`,
  138 unit tests (5 new SSE tests) pass.
- Linux: real app + phone app, the "reply streams in" check passes (text grows
  over time, ends complete, shown once in the desktop chat).

**Found and fixed on Windows CI**
- The single-instance lock was released right after start-up (the guard lived
  in eframe's one-shot creator closure), so a second launch started a second
  copy. `main` now keeps the guard until exit; a Windows unit test covers it.
- eframe shows the root window after its first paint even with
  `with_visible(false)`; `--background` now hides it again straight after.

**Verified on `windows-latest` (run 49688640871)**
- Installer smoke 18/18: 7.2 MB per-user installer, silent install without
  admin, Start menu shortcut, Run key with `--background`, Installed apps
  entry, background start with no window, second launch exits and brings the
  first window up, one process, clean uninstall (app stopped, files, shortcut
  and Run value removed).
- Phone over a real Cloudflare tunnel: "reply streams in" passes; all week 3
  phone and phone-settings checks, Sky overlay and week 1–2 runs still pass.

![After a second launch: one window](images/week4/01-after-second-launch.png)
![Reply streaming on the phone](images/week4/phone-00-streaming.png)

## 2026-12-16 · Week 3: phone access (PR #3)

**Built**
- `assistant-remote`: QR pairing (one-time 128-bit token, 5 min), device keys,
  end-to-end NaCl box sessions with ephemeral keys and replay counters, axum
  WebSocket server, embedded phone web app (strict CSP), shared chat history
  and approvals (first answer wins), JPEG screen streaming, optional mouse and
  keyboard control, Cloudflare quick tunnel (pinned `cloudflared`) with LAN
  fallback. See [features/remote.md](features/remote.md).
- Phone **Settings** screen: every week 2 Windows setting (theme, accent,
  wallpaper incl. a photo from the phone, taskbar, volume, brightness, Wi-Fi,
  Bluetooth, Settings pages) and WinAssist's own settings (provider, model,
  key, safety, tools, folders). Phone-access settings stay PC-only.
- New `wallpaper_list` tool (37 tools).
- Merged with Sky (PR #1): chat approvals reach phones, overlay approvals stay
  on the desktop.

**Found and fixed on Windows CI**
- The QR link was shown before the new tunnel address resolved
  (`ERR_NAME_NOT_RESOLVED` on the phone). WinAssist now waits until the
  address resolves (DNS-over-HTTPS) and serves the app (ADR-032).

**Verified on `windows-latest` (run 49668505199, real exe, real Cloudflare tunnel)**
- Phone flow in a Pixel 7 browser over the internet: pair, chat, approve a
  delete on the phone (file went to the Recycle Bin), reconnect, live screen.
- Phone Settings: dark mode, accent colour, taskbar left, built-in wallpaper,
  uploaded photo as wallpaper, "Wi-Fi off" denied on the phone's approval
  sheet, model and folder changed, bad folder refused. Registry and
  `config.json` checked afterwards: 6/6 pass, phone-access settings untouched.
- Sky overlay checks and week 1–2 smoke runs still pass; CI (fmt, clippy,
  tests on Windows MSVC and Linux) green.

![Desktop after phone changes](images/week3/desktop-after-phone-settings.png)
![Phone Settings on Windows](images/week3/01-this-pc.png)
![Live screen on the phone](images/week3/05-screen.png)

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
