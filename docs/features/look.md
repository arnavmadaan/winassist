# Feature: the look

WinAssist is a quiet page with one blue bar. You talk in the bar, and when
WinAssist needs you, the same bar asks. Nothing else on the page is coloured
in, so there is always one obvious place to look.

| Light | Dark | Phone |
|---|---|---|
| ![Empty chat, light](../images/look/start-light.png) | ![Empty chat, dark](../images/look/start-dark.png) | ![Chat on the phone](../images/look/phone-chat.png) |

On Windows, just after it was told to switch to dark mode:

![WinAssist on Windows in dark mode](../images/look/windows-dark.png)

An approval, a ringing alarm and the pop-up:

![An approval, a ringing alarm and the pop-up](../images/look/moments.png)

* **One bar.** Typing, listening, approving, pairing, an alarm and saving
  settings all happen in it. It is red only when the action is risky.
* **Plain text is for reading; anything with a fill can be pressed or typed
  in.** No boxes around things that do nothing.
* **Your request is a heading, the answer is text under it.** Steps are quiet
  lines that fold together when done. Failed and denied steps never fold.
* **The common things first.** Settings has six tabs in plain words. Technical
  options are under *More options*.
* **Easy to read.** The typeface is Atkinson Hyperlegible Next, drawn by the
  Braille Institute to keep similar letters apart.
* **Light or dark**: Settings → General → Appearance (default: same as Windows).
  The phone page follows the phone.

## Changing it

* Desktop: `crates/assistant-app/src/theme.rs` (palettes at the top, then type,
  icons and shared controls). Don't set colours in a screen; add to the theme.
* All windows must use one theme per frame (`theme::apply`): changing it halfway
  rebuilds the glyph texture and garbles the text.
* Phone: the variables at the top of `crates/assistant-remote/web/style.css`.
  Raise the cache version in `sw.js` after any change. The page's security rules
  allow no inline styles or `data:` images; icons are files in `web/icons/`.
* The fonts are made by `tools/fonts/build.py`, the phone's app icons by
  `tools/icon/build.py`.
* The pop-up has no accessibility tree, so its tests click by position:
  update `tools/ui-smoke/overlay.ps1`, `overlay-linux.sh` and
  `tools/voice-smoke/desktop-linux.sh` when its layout moves.
