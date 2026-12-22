# Feature: apps and processes

| Tool | Risk | What it does |
|---|---|---|
| `process_list` | Safe | Processes with PID, memory (MB), CPU %; filter by name; sort by memory/cpu/name. Takes two samples ~200 ms apart for CPU. |
| `app_open` | Normal / **Dangerous** | Opens an app by name (`notepad`, `chrome`, `code`), a full path, a document, a folder, or a URL via `ShellExecuteExW` (same as double-clicking / Win+R). Names Windows can't resolve are looked up in the Start menu's app list, Store apps included. Dangerous when arguments are given, the target is a shell/interpreter, or a script file. |
| `process_kill` | **Dangerous** | Ends a process by PID or every process with a name (`chrome` matches `chrome.exe`). Critical system processes and WinAssist itself are refused. |

Example prompts: "What's using the most memory?", "Close all Chrome windows",
"Open Spotify", "Open my Downloads folder".

Code: `crates/assistant-tools/src/processes.rs`, `winargs.rs` (Windows argument quoting).
