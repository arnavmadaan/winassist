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
| Remote control abuse | Controlling the PC from a phone (mouse, keyboard, tasks that operate apps, the Sky panel) is off by default and needs one setting that only the PC can change; screen frames are only sent while a phone viewer is open. |
| A phone task does something consequential in an app | Same classifier and approvals as the desktop overlay; the approval appears on the phone and the PC. Blocked apps, password fields and admin windows are refused. The app in front, its title and its selected text are sent to the model with each phone task (not for blocked apps). Taps and keys pressed by hand on the phone are not classified: they are the person's own input. |
| Phone Settings screen used to widen access | The phone can call only the 18 settings tools directly, with normal risk checks and approvals. It can't change phone-access settings (enable, transport, mouse control, confirm-all), and the PC validates every other field. API keys are write-only from the phone. Every change is shown on the PC. |
| Eavesdropping through the microphone | It opens only on a click, tap or the talk hotkey and closes after one request (silence, Esc, or 115 s at most); the phone page also stops when it goes to the background. Audio stays in memory, goes only to the speech service you chose, and neither audio nor transcripts are written to the log. |
| Misheard commands | Spoken text goes through the same risk checks and approvals as typed text; approvals can't be given by voice. |
| Photo uploads | Decoded and re-encoded on the PC (EXIF/location stripped), size-capped (6 MB), stored only in WinAssist's own wallpapers folder (newest 10 kept); only that folder, not the rest of the data folder, is usable as a wallpaper source. |
| Phone app injection | Strict CSP (`default-src 'self'`, no inline script), `X-Frame-Options: DENY`, `no-referrer`; all dynamic text is inserted with `textContent`. |
| Malicious `cloudflared` download | Pinned version and SHA-256; a mismatch is refused. A user-installed `cloudflared` on PATH is used as is. |
| Fake update | The app has an Ed25519 public key built in and ignores any update whose `latest.json` isn't signed with the matching private key; the installer must match the signed size and SHA-256, checked after download and again right before it runs. Only newer versions are accepted, so an old one can't be replayed. The address is fixed at build time and must be https. |
| Tampered or swapped download | Release installers carry a GitHub build attestation that ties the file to this repository, workflow and commit (`gh attestation verify`). The release job uses actions pinned to exact commits and no build cache. |
| Pull requests from strangers | Workflows for forks run with a read-only token and without secrets; the job that sees the signing secrets never runs for pull requests. |
| Leaked update key | The private key exists only as a GitHub Actions secret and in the owner's password manager. Whoever has it and can publish a release could ship an update, so guard both. |
| Cloudflare tunnel token theft | Stored in Credential Manager, never in config, logs or the command line. It only routes traffic; messages stay end-to-end encrypted. |
| Leftover public address after a crash | The tunnel programs are in a kill-on-close job object and end with WinAssist. |
| Links from the Tailscale program | Only `https://login.tailscale.com/` links are offered in Settings. |
| Malformed model output | Arguments are deserialised into typed structs; invalid JSON or schema mismatches become error results the model sees, never partial execution. |

## On-screen assistant

The overlay and screen tools read other apps' windows and can act in them, so
everything on screen is treated as untrusted input. Design: [features/sky.md](features/sky.md),
[plans/sky.md](plans/sky.md) §8.

| Threat | Mitigation |
|---|---|
| Prompt injection from a web page, email or document on screen | Screen content goes to the model inside `<screen untrusted="true">` / `<selection untrusted="true">` tags and the system prompt says it is data. More importantly, every consequential action is classified from the *real* element (name, role, app), not from what the model says, and asks first. Test page: `tools/test-pages/prompt-injection.html`. |
| Model clicks a destructive button | `risk.rs` classifies by whole words in the element name, automation id (camelCase split) and help text: delete, remove, send, submit, pay, purchase, transfer, uninstall, format drive, … plus Hindi/Spanish/French/German equivalents → Dangerous. Enter in a chat/mail composer (Teams, Slack, WhatsApp, Outlook, Gmail, …) counts as Send. |
| Approval fatigue / one approval turning into many | "Allow for this task" covers Normal-risk steps only, never Dangerous ones or screenshots, and ends with the turn. Stopping denies any open card; late approvals after a stop are dropped. |
| Typing into a password field | Refused outright; password values are never read, put in outlines, or matched by `screen_find`. |
| Secrets on screen sent to the provider | Outline, selection and context text pass through `redact.rs` (API keys, tokens, JWTs, PEM blocks, Luhn-valid card numbers, long random blobs → «redacted»). Screenshots can't be redacted, so WinAssist asks before the first screenshot (or together with the mouse, once per app and task) and screenshots can be turned off. |
| Password managers and other sensitive apps | Blocked-apps list (1Password, KeePass, Bitwarden, Dashlane, LastPass by default): no context capture, no actions. |
| Acting on the wrong window | Refs are generation-checked (stale refs are errors, not guesses); pixel actions check the point lies inside the target window and verify it is in the foreground first; the target window's elevation is checked (UIPI) and elevated windows are refused. |
| The mouse gets around the approval for a risky button | Mouse use is approved once per app and task. Before a click, WinAssist looks up the real control under the point; if it is risky (Delete, Send, Pay, …) the click is refused and the model has to use `ui_click`, which asks. Controls that an app does not expose to UI Automation can't be recognised this way; *Every time* in Settings → Safety asks before each action. |
| Runaway or hung automation | Every UIA call has a timeout on a dedicated thread that is replaced if an app hangs; Ctrl+Alt+Esc, Esc and Stop abort the agent task and set a stop flag that typing checks between characters; the overlay agent is capped at 40 steps. |
| Dangerous key chords | Win+L and Ctrl+Alt+Del are refused; Alt+F4, any Win combination and Ctrl+Shift+Esc need approval. |
| Clipboard leakage | The Ctrl+C fallback saves and restores the whole clipboard and marks its transient data as excluded from clipboard history and cloud clipboard. Edit controls are read with `EM_GETSEL` first so the clipboard isn't touched. |

## Installer and start-up (week 4)

* Installs per user without admin rights, so the installer can't touch
  system-wide settings or other users. Start at login is a per-user Run value
  pointing only at the installed exe (quoted path, fixed `--background` flag).
* The single-instance mutex and show event live in the session's `Local\`
  namespace: another user's session can't signal or block this copy.
* Streaming adds no new data flow: the same request goes to the same provider
  over TLS; deltas are display-only and phones get them inside the existing
  encrypted session.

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
* The installer and exe are not code-signed yet; SmartScreen warns on first
  run and users can't verify the publisher. The release scripts can sign as
  soon as there is a certificate, see
  [features/releases.md](features/releases.md). Download only from the repo's
  CI artifacts or releases.
* An update check tells GitHub this PC's IP address, like opening the releases
  page would. Nothing else is sent, and it can be switched off in Settings.
