# Feature: alarms, reminders and scheduled tasks

## Alarms and reminders (in-app)

| Tool | Risk | |
|---|---|---|
| `alarm_set` | Normal | `time` (local ISO 8601 or `HH:MM`), `label`, `kind` (`alarm` rings, `reminder` is quiet), `repeat` (`once`/`daily`/`weekdays`/`weekly`). |
| `alarm_list` | Safe | Upcoming items. |
| `alarm_cancel` | Normal | By id. |

* The model gets the current local time with every message and converts
  "in 20 minutes" / "tomorrow at 7" itself.
* When one fires: a Windows toast (alarms ring until dismissed, for up to 5 minutes), the window
  comes to the front with **Dismiss** / **Snooze 10 min**.
* Stored in `%APPDATA%\WinAssist\alarms.json`. The scheduler wakes at the next
  due time, whenever alarms change, and at least every 30 s (handles sleep and
  clock changes). Alarms missed while WinAssist was closed fire once on start,
  labelled "missed"; repeating ones then move to their next future time.
* The **Alarms (n)** menu in the header lists and cancels them.

## Windows Task Scheduler

| Tool | Risk | |
|---|---|---|
| `schedule_create` | **Dangerous** | `name`, `program`, `args`, `working_dir`, `trigger`: `once {at}`, `daily {at, every_days}`, `weekly {at, days[]}`, `at_logon`. |
| `schedule_list` | Safe | Tasks in `\WinAssist\` with next run time and status. |
| `schedule_delete` | **Dangerous** | |
| `schedule_run_now` | Normal | |

Runs even when WinAssist is closed. Implementation: Task Scheduler 1.2 XML →
UTF-16 temp file → `schtasks /Create /TN \WinAssist\<name> /XML <file> /F`.
Runs as you, least privilege, `StartWhenAvailable` (catch up after sleep),
not stopped on battery.

Example prompts: "Remind me to stretch every weekday at 4pm", "Wake me at 7",
"Every Monday at 9 open Outlook".

Code: `crates/assistant-tools/src/alarms.rs`, `scheduler.rs`.
