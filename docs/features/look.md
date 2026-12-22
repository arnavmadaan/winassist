# Feature: the look

WinAssist is one wall of board-marked concrete with paint on it. The idea comes
from brutalist buildings and their signs: show the material, show the
structure, and say what things are in large plain words. Nothing floats,
nothing is rounded, and controls share their walls instead of sitting in cards.

| Light | Dark | Phone |
|---|---|---|
| ![Empty chat, light](../images/look/start-light.png) | ![Empty chat, dark](../images/look/start-dark.png) | ![Chat on the phone](../images/look/phone-chat.png) |

On Windows, just after it was told to switch to dark mode:

![WinAssist on Windows in dark mode](../images/look/windows-dark.png)

![An approval, a ringing alarm and the pop-up](../images/look/moments.png)

* **One material.** Every surface is the same concrete, tinted by its colour.
  The mark is cast into the wall of an empty chat.
* **Paint has a job.** Cobalt: you, and the way forward. Coral: risky, broken,
  stop. Lime: a ringing alarm. The colours are the same in light and dark.
* **The line.** A painted line runs from what you asked through every step to
  the answer. A station is a finished step, a blinking one is working, and a red
  barrier is a step that failed or was denied.
* **Poured type.** Archivo, from very wide to very narrow. The latest request is
  set as large as fits, and picks the width that fills its slab.
* **Words, not icons.** Only the mark and two arrows are signs. Off and On are
  written out.
* **Motion is heavy.** Slabs drop and stop dead; nothing fades. A block rolls
  the line on while it works, and columns rise with your voice.
* **Light or dark**: Settings → General → Appearance (default: same as Windows).
  The phone page follows the phone.

## Changing it

* Desktop: `crates/assistant-app/src/theme.rs` (palettes at the top, then the
  concrete, type, shared controls and the line). Don't set colours in a screen;
  add to the theme.
* All windows must use one theme per frame (`theme::apply`): changing it halfway
  rebuilds the glyph texture and garbles the text.
* Phone: the variables at the top of `crates/assistant-remote/web/style.css`.
  Raise the cache version in `sw.js` after any change. The page's security rules
  allow no inline styles or `data:` images.
* The concrete and the app icons are made by `tools/concrete/build.py`, the
  fonts by `tools/fonts/build.py`.
* The pop-up has no accessibility tree, so its tests click by position:
  update `tools/ui-smoke/overlay.ps1` and `overlay-linux.sh` when its layout
  moves. The main window's tests use accessible names.
