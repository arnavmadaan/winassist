# Testing on real Windows

Week 1 was built in a Linux cloud box: everything compiles for
`x86_64-pc-windows-gnu`, clippy is clean on the Windows target, the Windows
test binaries build, and the platform-independent logic is unit-tested. These
need a real Windows 10/11 machine (or the `windows-latest` CI job):

## Automated
- [ ] `cargo test --workspace` on Windows (paths: case-insensitive sandbox, `\\?\` stripping, drive letters)
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` with MSVC

## Manual checklist
- [ ] First run opens Settings; saving a DeepSeek key shows it masked; the key appears in Credential Manager as `WinAssist/deepseek`
- [ ] "What's using the most memory?" → `process_list`
- [ ] "Open notepad" → Notepad opens without a prompt; "Open notepad with C:\x.txt" asks first
- [ ] "Close notepad" → approval dialog → process ends; trying `lsass` is refused
- [ ] "Save a note 'hello' to Desktop\test.txt", then "overwrite it with 'bye'" → second one asks first
- [ ] "Delete Desktop\test.txt" → asks → file is in the Recycle Bin
- [ ] "Find PDFs in Downloads from this week"
- [ ] "Remind me in 1 minute to stand up" → toast + pop-up, Snooze works
- [ ] "Alarm at <time> daily" → Alarms (1) menu shows it; restart app, it's still there
- [ ] Quit, wait past an alarm, start again → "Missed" pop-up
- [ ] "Every weekday at 9 open Outlook" → approval → visible in Task Scheduler under `\WinAssist\`; "run it now" works; "delete it" asks
- [ ] Non-English Windows locale: scheduled task dates are still correct (XML path)
- [ ] Close window → hides to tray; tray click reopens; tray Quit exits
- [ ] An approval request while hidden brings the window to the front
- [ ] Release build has no console window; log is written to `%APPDATA%\WinAssist\winassist.log`
- [ ] Switch provider to Claude and OpenAI with real keys; tool calls work (verify the OpenAI model id)
