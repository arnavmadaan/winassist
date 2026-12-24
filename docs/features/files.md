# Feature: files

| Tool | Risk | What it does |
|---|---|---|
| `files_list` | Safe | Entries in a folder with size and modified time; optional glob (`*.pdf`). |
| `files_read` | Safe | Text files up to 200 KB; binary files refused. |
| `files_write` | Normal / **Dangerous** if overwriting | Create, append, or (with `overwrite=true`) replace a text file. Creates parent folders. |
| `files_create_folder` | Normal | `mkdir -p`. |
| `files_move` | Normal | Move, rename or copy (`copy=true`). If the destination is a folder, the item goes inside it. Never overwrites. Falls back to copy+delete across drives. |
| `files_delete` | **Dangerous** | Moves to the Recycle Bin. Refuses to delete an allowed root. |
| `files_search` | Safe | Recursive search by name glob, contained text (files < 2 MB), and/or modified-within-N-days. Skips hidden folders, `node_modules`, `AppData`. Caps at 300k entries scanned. |

## Paths

The model can write `Downloads\report.pdf`, `~/Documents`, `%USERPROFILE%\x`,
or a full path. Aliases: `home`, `desktop`, `documents`, `downloads`,
`pictures`, `music`, `videos` (Windows Known Folders via `dirs`).

## Sandbox

Everything is checked against **Folders it may use** in Settings → Safety (default: your
user profile). See [SECURITY.md](../SECURITY.md).

## Example prompts

* "Move all PDFs in Downloads older than a week into Documents\Old PDFs"
* "Find the spreadsheet I edited yesterday with 'budget' in the name"
* "Save these meeting notes to Desktop\standup.md"

## Code

`crates/assistant-tools/src/files.rs`, `crates/assistant-core/src/tools/paths.rs`.
