# Feature: the look

| Light | Dark | Phone |
|---|---|---|
| ![Empty chat, light](../images/look/start-light.png) | ![Empty chat, dark](../images/look/start-dark.png) | ![Chat on the phone](../images/look/phone-chat.png) |

On Windows, just after it was told to switch to dark mode:

![WinAssist on Windows in dark mode](../images/look/windows-dark.png)

* **Colour has a job.** Cobalt: you, and the main action. Coral: risky actions,
  errors, stop. Lime: a ringing alarm. Everything else is neutral.
* **Type**: Archivo, wide and heavy for headings, regular for text.
* **Icons**: Phosphor, always with an accessible name and a tooltip.
* **Light or dark**: Settings → General → Appearance (default: same as Windows).
  The phone page follows the phone.

## Changing it

* Desktop: `crates/assistant-app/src/theme.rs` (palettes at the top, shared
  controls below). Don't set colours or sizes in a screen; add to the theme.
* Phone: the variables at the top of `crates/assistant-remote/web/style.css`.
  Raise the cache version in `sw.js` after any change.
* New icon: add its Phosphor name in `tools/fonts/build.py` and run it. It
  rewrites the font files and `icons.rs`.
* The pop-up has no accessibility tree, so its tests click by position:
  update `tools/ui-smoke/overlay.ps1` and `overlay-linux.sh` when its layout
  moves. The main window's tests use accessible names.
