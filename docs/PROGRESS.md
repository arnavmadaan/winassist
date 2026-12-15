# Progress log

## 2026-12-15 · Week 1 (built in a Linux cloud environment)

**Done**
- Workspace: `assistant-core`, `assistant-tools`, `assistant-app`.
- Provider layer: DeepSeek (default `deepseek-flash`, thinking off), OpenAI,
  Anthropic Claude, custom OpenAI-compatible. Handles DeepSeek
  `reasoning_content` replay and Claude thinking-block replay.
- Typed tool registry with generated schemas; assess-then-invoke; three risk
  levels; approval policy; per-tool enable/disable.
- 18 tools: files ×7, processes ×3, alarms ×3, Task Scheduler ×4, system ×1.
- Agent loop with step limit, error recovery, cancellation repair.
- Desktop app: chat, tool-call cards, approval modal, alarm pop-up with snooze,
  settings (provider/model/reasoning/key/safety/folders), tray, Credential
  Manager key storage, toasts.
- Headless CLI example for quick prompt testing.
- CI workflow for `windows-latest` + Linux cross-build.

**Verified here**
- 33 unit tests pass on Linux (providers' wire formats, agent loop, approvals,
  sandbox, file ops, alarms, task XML, schtasks parsing).
- `cargo clippy` clean for Linux and `x86_64-pc-windows-gnu`.
- Windows release exe builds (`winassist.exe`, ~13 MB).
- End-to-end: CLI and GUI driven against a mock OpenAI-compatible server:
  reminder set without a prompt, delete asked for approval and was denied, file
  kept (screenshots in `docs/images/`).

**Not verified yet (needs Windows or a real key)**
- Anything that calls Windows APIs at runtime: ShellExecuteEx, Credential
  Manager, toasts, tray, schtasks, Recycle Bin. Wine in the container was broken,
  so Windows test binaries were compiled but not run.
- Live calls to DeepSeek/OpenAI/Claude (no keys in the cloud environment).
- See [TESTING-ON-WINDOWS.md](TESTING-ON-WINDOWS.md).

**Next**
- Push to a GitHub repo so the Windows CI job runs.
- Week 2: settings tools + hotkey overlay (first Sky-style slice).
