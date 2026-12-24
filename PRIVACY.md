# WinAssist privacy

WinAssist has no accounts, no analytics and no server of its own. Its
settings, alarms and log stay on your PC, and keys are kept in Windows
Credential Manager.

It connects to other systems only for these things:

* **The AI provider you choose** (DeepSeek, OpenAI, Anthropic or your own
  server). It receives your messages and what WinAssist needs to answer them:
  results of the tools it runs, such as file names or the contents of a file
  you ask about, and, when it works in
  other apps, selected text, an outline of
  the window, or a screenshot. WinAssist asks before it takes the first
  screenshot of a session. Allowing it to use the mouse and keyboard in an app
  also allows screenshots of that app for the rest of the task. The provider's own privacy policy applies:
  DeepSeek <https://cdn.deepseek.com/policies/en-US/deepseek-privacy-policy.html>,
  OpenAI <https://openai.com/policies/>, Anthropic <https://www.anthropic.com/legal/privacy>.
* **A speech service**, only when you speak instead of typing. WinAssist listens
  only after you press a microphone button or the talk hotkey, and stops when
  you pause. The recording goes to the service set in Settings > Voice
  (DeepSeek, OpenAI, Groq or your own server), which sends back the text;
  WinAssist doesn't save or log either. The default uses a service you already
  saved a key for. A recording made on your phone goes to your PC first,
  end-to-end encrypted. The text is then handled like a typed message.
* **Update checks.** Shortly after it starts and every 12 hours, WinAssist asks
  GitHub whether there is a new version and downloads it. GitHub sees your IP
  address and nothing about you or your PC is added. Switch this off in
  Settings > General.
* **Phone access**, only if you turn it on. Messages between phone and PC are
  end-to-end encrypted; Cloudflare or Tailscale, whichever you pick, carries
  them and sees connection details such as IP addresses. WinAssist downloads
  Cloudflare's tunnel program from GitHub if it is needed, and checks its new
  address through Cloudflare's DNS service.
* **Web pages and apps you ask it to open.**

Uninstalling removes the program. To also remove your settings and log, delete
the folder %APPDATA%\WinAssist, and remove the entries that start with
"WinAssist" in Windows Credential Manager.

Questions: <https://github.com/arnavmadaan/winassist/issues>
