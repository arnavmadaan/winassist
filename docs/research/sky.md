# Research: OpenAI's Sky acquisition and a "Sky for Windows" plan

> Arnav asked for "what ChatGPT did with skydive". Our reading: **Sky**, the Mac
> app from Software Applications Inc., which OpenAI acquired on 2025-10-23 to
> bring into ChatGPT. To be confirmed with Arnav.

## What Sky is

* A natural-language layer that **floats over the desktop**, one click away.
* **Understands what's on screen**: which app is open and what you're doing.
* **Acts in your apps**: built-in integrations for Calendar, Messages, Notes,
  Safari, Finder, Mail and screenshots (e.g. "make an event from this
  conversation", "send this link with a summary to Sam").
* **Custom tools in natural language**, backed by shell scripts, AppleScript and
  Shortcuts. Worked with GPT-4.1 or Claude.
* Built by the founders of Workflow (which became Apple Shortcuts). OpenAI said
  it will bring Sky's deep macOS integration into ChatGPT so ChatGPT can act for
  users, not just answer.

## What's achievable on Windows (and how)

Windows actually exposes more of this than macOS does, mainly through **UI
Automation (UIA)**, the accessibility API every standard app implements.

| Sky capability | Windows building block | Effort | When |
|---|---|---|---|
| Floating, instant invoke | Global hotkey (`global-hotkey` crate, e.g. Alt+Space) → borderless always-on-top egui viewport near the cursor | 1 day | Week 2 (alongside settings) |
| Know the current app | `GetForegroundWindow` + process name + window title | hours | Week 2 |
| Know what's selected / being edited | UIA focused element → `TextPattern` selection, `ValuePattern`; clipboard fallback | 1–2 days | Week 2 |
| "Rewrite / reply to this" | Replace selection via UIA `ValuePattern` or clipboard + `SendInput` Ctrl+V | 1 day | Week 2 |
| Understand the whole window | UIA tree snapshot → compact text outline (names, roles, values, bounds); browser URL from the address bar | 2–3 days | Week 4 |
| Understand non-accessible apps | Screenshot of the active window (`PrintWindow`/Windows.Graphics.Capture) → vision model (`deepseek-flash` supports vision) | 1–2 days | Week 4 |
| Act in apps reliably | UIA patterns: Invoke (click), Value (type), Toggle, Selection, ExpandCollapse, Scroll — no pixel guessing | 3–4 days | Week 4 (this *is* the screen-control fallback) |
| Act when UIA isn't enough | `SendInput` mouse/keyboard grounded by screenshot + vision (computer use) | 2–3 days | Week 4 |
| App integrations (mail, calendar) | Outlook COM or Microsoft Graph (OAuth) | 3+ days | After month 1 |
| Custom tools in plain English | User "skills": the model drafts a PowerShell script + parameter schema; user reviews once; stored as TOML; runs as a `Dangerous` tool | 2–3 days | After month 1 |

### Design notes

* **Context only on invoke.** Nothing is captured in the background; when you
  press the hotkey, the overlay shows "chips" for what it will send (app name,
  selected text, window outline, screenshot). You can drop any chip before
  sending. Good for privacy and for a portfolio demo.
* **Accessibility first, pixels last.** UIA text is cheaper, faster and more
  accurate than screenshots; screenshots are the fallback for canvas apps.
* **Same safety model.** UIA actions are new `TypedTool`s with risk levels
  (typing into a field = Normal; clicking Send/Delete/Buy = Dangerous and
  needs approval).
* **Limits.** A non-elevated app can't read or drive elevated windows (UIPI);
  UAC prompts, the lock screen, DRM video and most games are off-limits;
  Electron/web apps expose UIA well, some custom-drawn apps don't.

### Demo script (target end of week 4)

1. Select a paragraph in any app → Alt+Space → "make this more concise" → text
   replaced in place.
2. In an Outlook/Gmail window → "turn this email into a calendar event
   tomorrow at 3" → reads the email via UIA, creates the event (approval shown).
3. On a settings page → "turn on dark mode here" → finds the toggle by UIA and
   flips it.

## Sources

* OpenAI announcement: https://openai.com/index/openai-acquires-software-applications-incorporated/
* TechCrunch: https://www.techcrunch.com/2025/10/23/openai-buys-sky-an-ai-interface-for-mac/
* MacRumors (Sky preview, May 2025): https://www.macrumors.com/2025/05/28/sky-ai-mac-app/
