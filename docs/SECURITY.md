# Security model

WinAssist lets a language model act on your PC, so the design assumes the
model can be wrong or manipulated (prompt injection through a file it reads, a
web page, a process name). The guard rails are in code, not in the prompt.

## Threats and mitigations

| Threat | Mitigation |
|---|---|
| Model deletes or overwrites the wrong thing | `files_delete` goes to the Recycle Bin and needs approval; `files_write` refuses to replace an existing file unless `overwrite=true`, and overwriting needs approval; `files_move` never overwrites. |
| Model runs arbitrary code | `app_open` with arguments, or targeting a shell/interpreter (`cmd`, `powershell`, `wscript`, `mshta`, `rundll32`, …) or a script file (`.bat`, `.ps1`, `.vbs`, `.lnk`, …) is `Dangerous` → approval. Program arguments are passed through `ShellExecuteExW` with proper quoting, never through a shell string. |
| Persistence via scheduled tasks | `schedule_create` is always `Dangerous`; tasks run as the current user at least privilege; tools only see and modify `\WinAssist\…` tasks; task names are restricted. |
| Killing critical processes | A deny-list (`csrss`, `lsass`, `winlogon`, `svchost`, `dwm`, PID ≤ 4, WinAssist itself, …) is refused outright; everything else needs approval. |
| Reading/writing outside user data | File tools only work inside allowed folders (default: your user profile). Paths are canonicalised (symlinks and `..` resolved) before the check. Deleting an allowed root itself is refused. |
| Prompt injection from tool output | The system prompt marks tool output as data; more importantly, every dangerous action still needs a human click showing the exact action. Tool output is clipped to 24 KB. |
| Approval fatigue | Only `Dangerous` actions prompt by default; the dialog shows a precise one-line summary plus the raw arguments. Users can opt into approving every change. |
| API key theft | Keys live in Windows Credential Manager, never in config or logs; the UI only shows the last 4 characters. |
| Settings changes the user didn't want | All setters return the previous values so they can be undone; setting tools only touch per-user (HKCU) settings, never machine-wide ones, and need no admin rights. |
| Going offline / locking yourself out | `wifi_disconnect` and turning the Wi-Fi radio off are `Dangerous` (approval), since they cut the model connection and remote access. |
| Wi-Fi password exposure | Masked in chat cards and approval dialogs (`redact_secrets`); never in summaries, results or logs. It is still sent to the model provider as part of the conversation, like anything you type. |
| Bluetooth MITM | Pairing auto-accepts only "confirm only"; PIN entry/comparison is left to Settings. Unpairing needs approval. |
| Settings pages as a URL launcher | `settings_open` takes an enum of 28 `ms-settings:` pages, not a string. |
| Wallpaper used to read arbitrary files | `wallpaper_set` only accepts image files inside allowed folders (or `C:\Windows\Web`). |
| Someone else connects to the phone server | Only phones holding a paired device key get a session; pairing needs a 128-bit one-time token shown on the PC's screen (5 min, single use). Failed handshakes are throttled. |
| Tunnel or network snooping / tampering | Every message is a NaCl box between the phone and PC keys with per-session ephemeral keys (forward secrecy); per-direction counters reject replays; any decrypt failure ends the session. |
| Lost or stolen phone | Remove it in Settings → Phone; its live session closes within 5 s and its key is refused. Dangerous actions still need approval; "Ask before every change requested from a phone" is available. |
| Remote control abuse | Mouse/keyboard control is off by default and needs a separate setting; screen frames are only sent while a phone viewer is open. |
| Phone Settings screen used to widen access | The phone can call only the 18 settings tools directly, with normal risk checks and approvals. It can't change phone-access settings (enable, transport, mouse control, confirm-all), and the PC validates every other field. API keys are write-only from the phone. Every change is shown on the PC. |
| Photo uploads | Decoded and re-encoded on the PC (EXIF/location stripped), size-capped (6 MB), stored only in WinAssist's own wallpapers folder (newest 10 kept); only that folder, not the rest of the data folder, is usable as a wallpaper source. |
| Phone app injection | Strict CSP (`default-src 'self'`, no inline script), `X-Frame-Options: DENY`, `no-referrer`; all dynamic text is inserted with `textContent`. |
| Malicious `cloudflared` download | Pinned version and SHA-256; a mismatch is refused. A user-installed `cloudflared` on PATH is used as is. |
| Malformed model output | Arguments are deserialised into typed structs; invalid JSON or schema mismatches become error results the model sees, never partial execution. |

## Known gaps (tracked)

* Toasts are attributed to PowerShell's AppUserModelID until we ship an
  installer that registers WinAssist's own.
* No per-tool rate limit yet (a looping model is capped at 16 steps per turn).
* Phone access: Cloudflare (the tunnel) serves the phone app's HTML/JS, so a
  compromised tunnel could serve modified code to the phone. Message contents
  stay end-to-end encrypted. Mitigation later: a stable self-hosted origin or
  an installed app with pinned code.
* A phone's key lives in that browser's storage; anyone who can use the
  unlocked phone can use WinAssist. Remove lost phones in Settings → Phone.
* The `files_read` tool can read any text file inside allowed folders; files
  with secrets (e.g. `.env`) are readable if you allow their folder. Consider
  narrowing allowed folders.
