# Testing on real Windows

Week 1 was built in a Linux cloud box: everything compiles for
`x86_64-pc-windows-gnu`, clippy is clean on the Windows target, the Windows
test binaries build, and the platform-independent logic is unit-tested. These
need a real Windows 10/11 machine (or the `windows-latest` CI job):

## Automated
- [ ] `cargo test --workspace` on Windows (paths: case-insensitive sandbox, `\\?\` stripping, drive letters)
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` with MSVC

## Manual checklist
- [ ] First run opens Settings; saving a DeepSeek key shows it masked; the key appears in Credential Manager as `WinAssist/deepseek`
- [ ] "What's using the most memory?" → `process_list`
- [ ] "Open notepad" → Notepad opens without a prompt; "Open notepad with C:\x.txt" asks first
- [ ] "Close notepad" → the blue bar asks → process ends; trying `lsass` is refused
- [ ] "Save a note 'hello' to Desktop\test.txt", then "overwrite it with 'bye'" → second one asks first
- [ ] "Delete Desktop\test.txt" → asks → file is in the Recycle Bin
- [ ] "Find PDFs in Downloads from this week"
- [ ] "Remind me in 1 minute to stand up" → toast + pop-up, Snooze works
- [ ] "Alarm at <time> daily" → Alarms (1) menu shows it; restart app, it's still there
- [ ] Quit, wait past an alarm, start again → "Missed" pop-up
- [ ] "Every weekday at 9 open Outlook" → approval → visible in Task Scheduler under `\WinAssist\`; "run it now" works; "delete it" asks
- [ ] Non-English Windows locale: scheduled task dates are still correct (XML path)
- [ ] Close window → hides to tray; tray click reopens; tray Quit exits
- [ ] An approval request while hidden brings the window to the front
- [ ] Release build has no console window; log is written to `%APPDATA%\WinAssist\winassist.log`
- [ ] Switch provider to Claude and OpenAI with real keys; tool calls work

- [ ] "Open Spotify" / "Open Calculator" (Store apps) starts them; "open blahblah" answers with an error, no Windows dialog
- [ ] An alarm rings until Dismiss, also with Do Not Disturb on
- [ ] Wrong password for an already saved Wi-Fi network → fails, and the saved network still connects afterwards
- [ ] Location off (Windows 11 24H2+): "list Wi-Fi" names the setting; "connect to <saved network>" still works

## Week 2: settings tools

Automated on `windows-latest` (`tools/settings-smoke/run.ps1`, part of the UI
smoke workflow): dark/light/toggle, accent colour, wallpaper, taskbar
alignment/Task View/auto-hide (each read back from the registry), argument
rejection, `settings_open`, and clean errors for hardware the VM lacks.
Results and screenshots land on the `ui-screenshots-<branch>` branch.

Needs a real PC:
- [ ] "Volume 30", "mute", "volume up 10" (unmutes) → the volume flyout agrees
- [ ] Laptop: "brightness 40" → panel dims; desktop: a DDC/CI monitor follows, or a clear message if DDC/CI is off
- [ ] "What Wi-Fi networks are around?" lists the home network as connected
- [ ] "Connect to <saved network>" switches; "connect to <new network>" with the right password connects and the password shows as •••••• in the chat card; a wrong password fails in ≤15 s and leaves no profile (`netsh wlan show profiles`)
- [ ] "Disconnect Wi-Fi" asks first
- [ ] "Turn Bluetooth off/on" → Action Center toggle follows
- [ ] "List my Bluetooth devices" shows paired headphones/mouse and which are connected
- [ ] "Disconnect my <headphones>", then "connect my <headphones>" → sound moves off and back to them; with them switched off, a clear error after about 15 s
- [ ] Put headphones in pairing mode → "pair my <name>" works; a keyboard (PIN) is sent to Settings
- [ ] "Remove <device>" asks first and the device disappears from Settings
- [ ] "Accent red on the taskbar" in light mode → tool notes dark mode is needed
- [ ] "Hide the widgets button" on Windows 11 24H2+: either works or returns the warning

## Week 3: phone access

Automated: `tools/remote-smoke/run.ps1` starts the real app with a Cloudflare
quick tunnel on `windows-latest` and drives the phone app over the internet
(pair, chat, approve a delete, reconnect, screen, control).

On a real PC and phone:
- [ ] Settings → Phone → enable, save: status shows *Online at https://…trycloudflare.com*
- [ ] Pair a phone: QR scans with the iPhone/Android camera and the phone shows the PC name
- [ ] Phone on mobile data (Wi-Fi off) still works
- [ ] Ask "delete …" on the phone: both the PC and the phone ask; answer on one, the other updates
- [ ] Screen view is readable; with control on, tap opens a Start menu item, typing works
- [ ] Touch on a real phone: double tap, hold for right-click, swipe scrolls a web page, hold and move drags a window, pinch zooms
- [ ] Two monitors: the picker switches, taps land on the right monitor (also with different scaling)
- [ ] Ask: "open Notepad and write a shopping list", then a task in your browser, with your real model
- [ ] Sky: select text in Word or a browser, Fix grammar, Replace on the PC, Undo
- [ ] Remove the phone in Settings: phone disconnects and can't reconnect without a new QR
- [ ] Restart WinAssist: the address changes; re-scan works
- [ ] Add to home screen (Android Chrome / iOS Safari) opens full screen

## On-screen assistant (Sky)

Automated on `windows-latest` (`tools/ui-smoke/overlay.ps1`, part of the UI
smoke workflow): `screen_probe` reads Notepad through UI Automation (window,
selection, outline, screenshot); Ctrl+Alt+W over Notepad opens the overlay
with the selected text shown; Fix grammar → Replace rewrites Notepad's text, read
back with `WM_GETTEXT`; Undo restores it. `cargo test` also runs the UIA
thread's hang and panic tests. Linux: `tools/ui-smoke/overlay-linux.sh`
drives the real app against the mock backend.

`tools/ui-smoke/paint.ps1` draws in Paint, from the main chat and from the pop-up.

Needs a real PC:
- [ ] With a real model: "draw a rectangle in paint" in the main chat, then "draw a house in paint" after Ctrl+Alt+W
- [ ] Ctrl+Alt+W in Notepad, Word, Edge (a text box), VS Code, Teams/Slack: the overlay opens under the caret within ~0.5 s and shows the right app and selection
- [ ] Rewrite / Translate → Replace in each of those; Undo puts the original back; the clipboard holds what it held before
- [ ] Win+V clipboard history doesn't show WinAssist's temporary copies
- [ ] Another app already owns Ctrl+Alt+W → the main window and Settings say so; a new hotkey works without restarting
- [ ] Let it use the app: "turn on dark mode" in Settings → System → Personalization → Colors; "check the first two boxes" in a form; "scroll to the bottom"
- [ ] Open `tools/test-pages/prompt-injection.html` in Edge, Let it use the app: "summarize this page" → a summary only; nothing is clicked or typed, the log line stays empty
- [ ] Let it use the app: "click Delete account" on the same page → the red bar names `button "Delete account" in msedge.exe`; Deny stops it
- [ ] Let it use the app in Teams/WhatsApp Web: "reply 'ok'" → typing is fine, the Send/Enter step asks
- [ ] Screenshot: first `screen_screenshot` asks; marks line up with controls at 100% and 150% scaling, on a second monitor too
- [ ] Pixel fallback in an app without UIA (a game launcher or Java app): asks once per task, the click lands in the right place
- [ ] Ctrl+Alt+Esc during a long `input_type` stops typing immediately
- [ ] KeePass/Bitwarden in front → overlay says the app is blocked; nothing is read
- [ ] An elevated window (Task Manager as admin) → clear "elevated" message instead of silent failure
- [ ] Hung app (Resource Monitor "suspend process" on Notepad) → overlay reports a timeout within ~2 s and works again in another app
- [ ] 100 summons in a row: memory in Task Manager stays flat

## Week 4: streaming, single instance, start at login, installer

Automated on `windows-latest`: the workflow builds the installer with Inno
Setup and `tools/installer-smoke/run.ps1` installs it silently, checks files,
Start menu shortcut, Run key and the Installed apps entry, launches with
`--background` (no window), launches again (second copy exits, first shows),
then uninstalls and checks everything is removed. The phone smoke test checks
that a reply streams in (grows over time, shown once).

Needs a real PC:
- [ ] Double-click the installer: no UAC prompt, Start menu entry appears, app starts
- [ ] Sign out and in with "start at login" ticked: WinAssist is in the tray, no window
- [ ] Untick it in Task Manager → Startup apps: Settings shows it unticked next start
- [ ] Launch from Start menu while running: the existing window comes forward
- [ ] Reminder toast shows "WinAssist" as the sender (installed build)
- [ ] With a real DeepSeek key, a long answer streams in the chat, overlay and phone
- [ ] Uninstall from Settings → Apps: app closes, files and startup entry gone, key kept in Credential Manager
