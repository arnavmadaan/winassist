# Roadmap (target: usable by 2026-12-27)

| Week | Scope | Status |
|---|---|---|
| 1 | Core: chat UI, BYOK, provider layer (DeepSeek/OpenAI/Claude), typed tools, approvals, files, processes, alarms, Task Scheduler, tray | **Done in cloud; needs Windows test pass** |
| 2 | Windows settings tools: wallpaper, light/dark mode, accent, taskbar (auto-hide, alignment, search, buttons), Wi-Fi (list/connect/disconnect via WLAN API), Bluetooth (list/pair/unpair, radio on/off via WinRT), volume, brightness, Settings pages. The Sky-style overlay is tracked separately in [research/sky.md](research/sky.md). | **Done in cloud; CI-verified on windows-latest; hardware tools need a real PC** |
| 2b | **Sky S0–S3** (see [plans/sky.md](plans/sky.md), [features/sky.md](features/sky.md)): hotkey overlay, app + selection context, quick actions, replace in place. | **Merged (PR #1)** |
| 3 | Phone access over the internet: Cloudflare quick tunnel (no account), QR pairing with device keys, end-to-end encryption, installable phone web app, approvals on the phone, live screen with optional control, and a phone Settings screen for every Windows and WinAssist setting. | **Done in cloud; CI runs the real app over a real tunnel on windows-latest** |
| 5 | **Operate the whole PC from the phone**: tasks in any app with Sky's screen reading, approvals over the live screen, touch gestures, shortcuts, monitor choice, Sky panel. See [features/phone-control.md](features/phone-control.md). | **Done in cloud; CI drives Notepad from the phone page on windows-latest** |
| 3+ | ~~Stable phone address~~ (done, [features/remote.md](features/remote.md#permanent-address)), H.264/WebCodecs streaming, push notifications for approvals. | Next |
| 4 | **Sky S4–S7**: window outline, screenshots + set-of-marks, UIA actions with risk classifier, pixel fallback, hardening. Streaming responses, start at login, single instance, installer (Inno Setup, per-user). | **Sky merged (PR #1); week 4 polish done in cloud, CI installs/uninstalls on windows-latest** |
| 4+ | Auto-update and release workflow ([features/releases.md](features/releases.md)), signing scripts. Crash reporting. | **Update and signing groundwork done; needs an update key, a public place for releases and a certificate** |
| Voice | Speak instead of typing in the chat, the on-screen assistant and the phone page ([features/voice.md](features/voice.md)). | **Done in cloud; needs a real microphone and key** |
| Later | Native Android app, custom natural-language skills, Outlook/Graph integrations. | Ideas |
