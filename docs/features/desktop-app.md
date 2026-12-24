# Feature: desktop app (chat, tray, settings, approvals)

* **Chat**: Enter sends, Shift+Enter adds a line. Each step shows as a quiet
  line with a sign (working, done, failed, denied); click it for the arguments
  and the raw result. Several finished steps fold into one line; failed and
  denied ones always stay visible. While it works, the send button stops it.
  **New chat** clears history. An empty chat offers four things to try.
* **Approvals**: the bar you type in turns into the question, blue for ordinary
  changes and red for risky ones. **Details** shows the raw arguments.
  Allow / Deny (Esc = Deny). Requests queue if several arrive.
* **Tray**: left-click opens; menu has Open and Quit. Closing the window hides
  it (setting). Approvals and alarms bring the window back.
* **Settings** (a screen with six tabs, Esc goes back): Model, Voice, Pop-up,
  Phone, Safety (when to ask, folders, what it can do) and General (appearance,
  background, updates). Rarely needed options are folded away. A bar asks to
  save once something has changed.
* **First run**: if no key is stored, Settings opens with a link to get a DeepSeek key.

Code: `crates/assistant-app/src/`: `ui.rs`, `ui/chat.rs`, `ui/settings.rs`, `theme.rs`, `markdown.rs`, `worker.rs`, `tray.rs`, `secrets.rs`,
`notify.rs`, `icon.rs` (icon drawn in code).
