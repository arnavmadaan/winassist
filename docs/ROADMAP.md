# Roadmap (target: usable by 2026-12-27)

| Week | Scope | Status |
|---|---|---|
| 1 | Core: chat UI, BYOK, provider layer (DeepSeek/OpenAI/Claude), typed tools, approvals, files, processes, alarms, Task Scheduler, tray | **Done in cloud; needs Windows test pass** |
| 2 | Windows settings tools: wallpaper, light/dark mode, accent, taskbar (auto-hide, alignment, search, buttons), Wi-Fi (list/connect/disconnect via WLAN API), Bluetooth (list/pair/unpair, radio on/off via WinRT), volume, brightness, Settings pages. The Sky-style overlay is tracked separately in [research/sky.md](research/sky.md). | **Done in cloud; CI-verified on windows-latest; hardware tools need a real PC** |
| 3 | Phone access over the internet: Cloudflare quick tunnel (no account), QR pairing with device keys, end-to-end encryption, installable phone web app, approvals on the phone, live screen with optional control, and a phone Settings screen for every Windows and WinAssist setting. | **Done in cloud; CI runs the real app over a real tunnel on windows-latest** |
| 3+ | Stable phone address (named tunnel or self-hosted relay), H.264/WebCodecs streaming, multi-monitor, push notifications for approvals. | Next |
| 4 | Screen control fallback via UI Automation + screenshot/vision + SendInput, streaming responses, start at login, single instance, installer (MSIX/Inno) with its own toast identity, polish. | Planned |
| Later | Native Android app, voice input, custom natural-language skills, Outlook/Graph integrations. | Ideas |
