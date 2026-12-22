# Operating the PC from the phone

On the phone, open **Screen**. You see the PC live, with three ways to work on
it below the picture. All three need **Allow paired phones to control this PC**
(Settings → Phone on the PC, or the checkbox next to the QR code). Only the PC
can change that setting.

| Tab | What it does |
|---|---|
| **Ask** | Say what you want ("open Notepad and write a shopping list"). WinAssist opens and operates the apps itself while you watch. The line under the picture shows what it is doing; **Stop** ends it. Messages sent from the normal chat can do the same. |
| **Touch** | Your finger is the mouse, and there is a keyboard row. |
| **Sky** | The [on-screen assistant](sky.md) for whatever is open on the PC: it shows the selected text, fixes, rewrites, translates or explains it, and puts the result back. The list at the top switches apps. |

Risky steps (sending, deleting, paying, closing a window, …) ask first, on top
of the picture and in the desktop window. The first answer counts.

## Touch

| On the phone | On the PC |
|---|---|
| Tap | Click |
| Double tap | Double click |
| Hold | Right click |
| Swipe | Scroll |
| Hold, then move | Drag |
| Pinch, or two fingers | Zoom and move the picture (the PC doesn't change) |
| Ctrl, Alt, Shift or Win, then a key or letter | That shortcut |

## How it works

* **Tasks:** `Command::SendFromPhone` runs the normal chat agent with the
  screen tools, `CONTROL_ADDENDUM` and a `<screen>` block describing the app in
  front (app, title, selected text). The session follows the foreground window
  (ADR-038). `window_wait` waits for an app that is starting.
* **Approvals:** same classifier as the overlay (`risk.rs`), delivered through
  the hub. While a phone is connected, its approvals don't raise the desktop
  window over the app being operated (ADR-039).
* **Touch and keys:** `web/control.js` turns touches into `InputEvent`s;
  `winscreen.rs` maps them to the chosen monitor and sends them with the same
  `SendInput` code Sky uses.
* **Picture:** one monitor, JPEG, up to 8 frames a second. The phone
  acknowledges frames so a slow link never builds up a delay, and unchanged
  frames aren't sent (ADR-041).
* **Sky panel:** `phone_sky.rs` (`SkyContext`, `SkyQuick`, `SkyReplace`,
  `SkyUndo`, `FocusWindow`).
* **Awake:** Windows is kept from sleeping while a phone watches or such a task
  runs. It is not kept awake otherwise: a PC that is asleep can't be reached.

## Limits

* Windows doesn't let apps touch the lock screen, UAC prompts or windows that
  run as administrator. If the PC is locked you can't unlock it from the phone.
* Raw mouse clicks by the assistant (when an app exposes no controls) ask every
  time by default. *Settings → On-screen assistant → Raw mouse/keyboard → Ask
  once per task* on the PC makes long tasks in such apps practical.
* `window_wait` picks an already open window if one matches.
* Reading the selection may press Ctrl+C in the app and restore the clipboard,
  like the overlay; the same setting turns it off.

## Testing

* `tools/remote-smoke/linux.sh`: `gestures.cjs` checks the exact input each
  gesture produces (demo server); `control.cjs` runs a task, denies an approval
  and uses Sky (real app, pretend mail window).
* Windows CI: `control.cjs` opens and writes in the real Notepad over the
  tunnel, denies Alt+F4, types, and fixes the text with Sky; `run.ps1` then
  reads Notepad to compare.
