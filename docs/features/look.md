# Feature: the look

WinAssist is built from blocks. The page is board-marked concrete, thick dark
joints run between the blocks, and there is one painted blue bar. You talk in
the bar, and when WinAssist needs you, the same bar asks. So there is always one
obvious place to look.

| Light | Dark | Phone |
|---|---|---|
| ![Empty chat, light](../images/look/start-light.png) | ![Empty chat, dark](../images/look/start-dark.png) | ![Chat on the phone](../images/look/phone-chat.png) |

On Windows, just after it was told to switch to dark mode:

![WinAssist on Windows in dark mode](../images/look/windows-dark.png)

An approval, a ringing alarm and the pop-up:

![An approval, a ringing alarm and the pop-up](../images/look/moments.png)

* **One bar.** Typing, listening, approving, pairing, an alarm and saving
  settings all happen in it. It is orange only when the action is risky, and
  lime when an alarm rings.
* **Depth shows what to do.** The light comes from the upper left everywhere, as
  in the logo. A block that stands out can be pressed, and goes in while you
  press it. What you type in is a hollow. Chosen options stay pressed in. Plain
  text is only for reading.
* **Your request is a heading, the answer is text under it.** A blue line runs
  from the request through its steps to the end of the answer. Steps fold
  together when done; failed and denied steps never fold.
* **The common things first.** Settings has six tabs in plain words. Technical
  options are under *More options*.
* **Square.** Nothing is rounded.
* **One typeface**, Archivo, from narrow to wide. Headings are heavy and wide;
  the question on the bar is a little lighter and picks the width that fits.
* **Light or dark**: Settings → General → Appearance (default: same as Windows).
  The phone page follows the phone.

## Changing it

* Desktop: `crates/assistant-app/src/theme.rs` (palettes at the top, then type,
  icons and shared controls). Don't set colours in a screen; add to the theme.
  Depth comes from `raise`, `sink` and `key` there, and from `--up`, `--low` and
  `--in` in the phone's stylesheet.
* All windows must use one theme per frame (`theme::apply`): changing it halfway
  rebuilds the glyph texture and garbles the text.
* Phone: the variables at the top of `crates/assistant-remote/web/style.css`.
  Raise the cache version in `sw.js` after any change. The page's security rules
  allow no inline styles or `data:` images; icons are files in `web/icons/`.
* The fonts are made by `tools/fonts/build.py` and the concrete by
  `tools/concrete/build.py`.
* The logo is a set of finished pictures: three blocks and a star in a framed
  dark tile. `tools/icon/build.py` puts new files in place for the window, tray,
  .exe and phone. Don't scale, tint or crop them. On the phone the logo is grey
  while it isn't connected.
* The pop-up has no accessibility tree, so its tests click by position:
  update `tools/ui-smoke/overlay.ps1`, `overlay-linux.sh` and
  `tools/voice-smoke/desktop-linux.sh` when its layout moves.
