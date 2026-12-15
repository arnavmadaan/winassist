# Feature: desktop app (chat, tray, settings, approvals)

* **Chat**: Enter sends, Shift+Enter adds a line. Each tool call shows as a
  collapsible row: `[…]` running, `[OK]`, `[Failed]`, `[Denied]`, with the
  arguments and the raw result inside. **Stop** cancels the turn; **New chat**
  clears history. Hover the model name for token usage this session.
* **Approval dialog**: modal, shows the one-line summary and the raw arguments.
  Allow / Deny (Esc = Deny). Requests queue if several arrive.
* **Tray**: left-click opens; menu has Open and Quit. Closing the window hides
  it (setting). Approvals and alarms bring the window back.
* **Settings**: provider, model (with suggestions), base URL, reasoning level;
  API key save/remove (Credential Manager); safety mode; per-tool on/off;
  allowed folders; close-to-tray.
* **First run**: if no key is stored, Settings opens with a link to get a DeepSeek key.

Code: `crates/assistant-app/src/` — `ui.rs`, `worker.rs`, `tray.rs`, `secrets.rs`,
`notify.rs`, `icon.rs` (icon drawn in code).
