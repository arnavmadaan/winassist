# Feature: desktop app (chat, tray, settings, approvals)

* **Chat**: Enter sends, Shift+Enter adds a line. Each tool call shows as a
  row with a state icon (working, done, failed, denied); click it for the
  arguments and the raw result. The red stop button cancels the turn; **New
  chat** clears history. Hover the model name for token usage this session.
  An empty chat offers four things to try.
* **Approval dialog**: modal, shows the one-line summary and the raw arguments.
  Risky actions are red. Allow / Deny (Esc = Deny). Requests queue if several arrive.
* **Tray**: left-click opens; menu has Open and Quit. Closing the window hides
  it (setting). Approvals and alarms bring the window back.
* **Settings** (a screen with seven tabs, Esc goes back): provider, model (with suggestions), base URL, reasoning level;
  API key save/remove (Credential Manager); safety mode; per-tool on/off;
  allowed folders; close-to-tray; light, dark or same as Windows.
* **First run**: if no key is stored, Settings opens with a link to get a DeepSeek key.

Code: `crates/assistant-app/src/`: `ui.rs`, `ui/chat.rs`, `ui/settings.rs`, `theme.rs`, `markdown.rs`, `worker.rs`, `tray.rs`, `secrets.rs`,
`notify.rs`, `icon.rs` (icon drawn in code).
