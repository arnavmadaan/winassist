# On-screen assistant ("Sky")

Press **Ctrl+Alt+Space** in any app. A small WinAssist window opens next to
your cursor or text caret, already knowing which app you are in and what text
you selected. From there you can rewrite or translate the selection in place,
ask about what is on screen, or (with **Let it use the app** on) let WinAssist operate
the app for you.

![Overlay over the mock mail app](../screenshots/sky/01-overlay.png)

The design and phase plan are in [plans/sky.md](../plans/sky.md); the
background research is in [research/sky.md](../research/sky.md).

## Using it

| You want to | Do this |
| --- | --- |
| Fix, shorten, rephrase or translate text | Select it, press Ctrl+Alt+Space, click **Fix grammar** / **Shorter** / **Rewrite** / **Formal** / **Casual** / **Translate to …**, then **Replace** |
| Put the result elsewhere | **Insert below** (keeps your text and adds the result after it) or **Copy** |
| Undo a replacement | **Undo** in the overlay (sends Ctrl+Z to the app), or Ctrl+Z yourself: Replace gives the app focus back, which usually closes the overlay |
| Ask about the selection | Type a question and press Enter. With text selected and **Let it use the app** off, WinAssist answers or transforms; it only replaces your text if the model explicitly says so and you press Replace |
| Have WinAssist do something in the app | Turn on **Let it use the app**, type the task ("turn on dark mode", "fill the form with …"), press Enter |
| Stop it | **Esc** in the overlay, the stop button in the bar, or **Ctrl+Alt+Esc** from anywhere |
| Continue in the main window | **Open in chat** moves the conversation into the chat window |
| Close | Esc (when idle), click elsewhere, or press Ctrl+Alt+Space again |

The line under the bar shows what will be sent with your prompt: the app
(always), the selected text, and optionally the window outline (**Whole window**).
A tick means it goes along; click to leave it out or add it back.

![Fix grammar result](../screenshots/sky/02-fix-grammar.png)

On Windows (CI, Notepad): the overlay with the selection, then Notepad after **Replace**.

![Overlay over Notepad on Windows](../screenshots/sky/windows-fix-grammar.png)
![Notepad after Replace](../screenshots/sky/windows-replaced.png)
![Agent turning on dark mode](../screenshots/sky/04-agent.png)
![Approval for a destructive button](../screenshots/sky/05-approval.png)

## Settings (Settings → Pop-up)

- **Turn on the pop-up**, **Open it** (default `Ctrl+Alt+Space`) and **Stop
  everything** (default `Ctrl+Alt+Escape`). If another app owns a shortcut, the
  error is shown here; pick another combination.
- **Selected text** (on) and **The whole window** (off): what goes along when
  the pop-up opens.
- **Screenshots** (on; each session still asks once before the first one).

Under **More options**:

- **Copy text an app won't share** (on): for apps that don't expose their
  selection through UI Automation, WinAssist presses Ctrl+C and restores your
  clipboard right after. The copy is hidden from clipboard history and cloud sync.
- **Operate apps from the main chat too** (off).
- **Think harder** (off): better at long screen tasks, but slower.
- **Raw mouse and keyboard**: *Ask every time* (default), *Once per task*, or
  *Off*. Clicking at coordinates and typing raw keys are the fallback for apps
  whose controls aren't exposed to UI Automation.
- **Private apps**: glob patterns of executables WinAssist never reads or
  touches. Password managers are blocked by default.

## How it works

```
hotkey (WM_HOTKEY, UI thread) ── reads the foreground HWND first
   │
   ▼
worker: OverlaySummon ─► ScreenBackend.capture_context(hwnd)   (UIA thread, 2 s timeout)
   │                        app/window, selection, focused element, URL
   ▼
overlay (egui immediate viewport, always on top, no taskbar)
   │  quick action ─► quick::run (one LLM call, no tools) ─► Replace (SetValue or paste) ─► verify
   │  agent prompt ─► Agent with screen tools + <screen untrusted="true"> context block
   ▼
ScreenBackend (Windows: UI Automation via `uiautomation`, SendInput, PrintWindow)
```

- **Crate:** `crates/assistant-screen` (portable logic + `win/` backend), types
  in `assistant-core::screen`. See [ARCHITECTURE.md](../ARCHITECTURE.md).
- **UIA thread:** every UI Automation call runs on one dedicated thread with a
  timeout. A hung app makes that request fail with `Timeout`; the thread is
  replaced and the next request works (tested on Windows CI).
- **Refs:** the snapshot outline names elements `e1`, `e2`, … Refs keep
  counting across snapshots, so a ref from an old snapshot is detected as
  stale instead of silently hitting the wrong element.
- **Outline:** a compact text tree (≈6k token budget): unnamed containers are
  hoisted, offscreen nodes skipped, long lists collapsed, passwords never
  included, secrets redacted.
- **Screenshots:** PrintWindow (falls back to a screen copy), downscaled to
  1280 px, JPEG q80, optional numbered marks on interactive elements. Sent to
  vision models as image parts (DeepSeek/OpenAI `image_url`, Claude `image`
  blocks); text-only models get a note instead. Old screenshots are pruned
  from history (2 kept).
- **Safety:** see [SECURITY.md](../SECURITY.md#on-screen-assistant). Every
  action names the real element and app in its approval card; destructive
  words (delete, send, pay, …, also Hindi/Spanish/French/German) and send
  buttons in chat apps always ask; password fields are refused; screen text is
  wrapped as untrusted data.

## Tools the model gets (overlay agent)

| Tool | Risk | What it does |
| --- | --- | --- |
| `screen_context` | Safe | App, window, selection, focused element |
| `screen_snapshot` | Safe | Outline of the window with refs |
| `screen_find` | Safe | Search elements by text/kind |
| `screen_read_text` | Safe | Full text of a document/edit element |
| `screen_screenshot` | Asks once | Screenshot (with marks) as an image |
| `window_list`, `window_focus` | Safe / Normal | List and switch windows |
| `ui_click`, `ui_set_text`, `ui_toggle`, `ui_select`, `ui_scroll` | Classified per element | Act through UI Automation patterns |
| `ui_keys` | Classified per key | Key chords to the target (Win+L, Ctrl+Alt+Del refused) |
| `replace_selection` | Normal | Replace the captured selection |
| `input_click_at`, `input_type`, `input_keys`, `input_scroll` | Pixel policy | SendInput fallback, bounds-checked to the target window |

## Testing

- Linux: `cargo test --workspace` (risk table, outline goldens, refs,
  redaction, marks, provider JSON, 7 agent integration tests on the mock
  backend), plus `tools/ui-smoke/overlay-linux.sh` which runs the real app
  with `WINASSIST_SCREEN_MOCK=1` under Xvfb and clicks through quick action,
  Replace, an agent toggle, an approval and Esc (screenshots above).
- Windows CI: `cargo test` (includes UIA-thread hang/panic tests),
  `tools/ui-smoke/overlay.ps1` (UIA probe on Notepad, hotkey → overlay →
  Fix grammar → Replace → read back; Undo is checked when the overlay is still open). Screenshots land on the
  `ui-screenshots` branch.
- Manual matrix: [TESTING-ON-WINDOWS.md](../TESTING-ON-WINDOWS.md#on-screen-assistant).

## Known limits and differences from the plan

- The overlay is an *immediate* viewport created on each summon instead of a
  hidden deferred one; with eframe 0.38 this avoids keeping a second window
  alive and the measured summon-to-draw time is still ~10 ms (ADR-028).
- Approvals also appear on paired phones; whoever answers first wins. The same
  assistant is available from the phone, see [phone-control.md](phone-control.md).
- Screenshot consent is per overlay session ("once"), not "always for this app".
- The overlay doesn't collapse to a pill while the agent runs, and the
  approval card shows text, not a cropped screenshot with the click point.
- The highlight flashes for 350 ms before an action instead of staying on
  while the approval card is open.
- Browser URL detection uses English address-bar names; localized browsers
  fall back to the window title.
- No token streaming in the overlay yet (quick actions take one round trip).
- UI Automation actions don't require the target to be in the foreground;
  only pixel actions verify the foreground window first.
