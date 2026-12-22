//! File tools: list, read, write, create folder, move/copy/rename, delete (to
//! Recycle Bin), search. All paths go through the sandbox in
//! `assistant_core::tools::paths`.

use assistant_core::policy::Risk;
use assistant_core::tools::paths::resolve_allowed;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use chrono::{DateTime, Local};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;

pub fn register(r: &mut ToolRegistry) {
    r.register(FilesList)
        .register(FilesRead)
        .register(FilesWrite)
        .register(FilesCreateFolder);
    r.register(FilesMove)
        .register(FilesDelete)
        .register(FilesSearch);
}

/// Bytes of text returned by one `files_read` call. Below the agent's limit
/// for a tool result, so the model always sees the whole piece it asked for.
const READ_CHUNK: usize = 16_000;
/// Largest file `files_read` opens.
const MAX_FILE: u64 = 20_000_000;

fn ok(risk: Risk, summary: String) -> Result<Assessment, ToolError> {
    Ok(Assessment { risk, summary })
}

fn io(e: std::io::Error, p: &Path) -> ToolError {
    ToolError::Failed(anyhow::anyhow!("{}: {e}", p.display()))
}

fn modified(meta: &std::fs::Metadata) -> Option<String> {
    meta.modified().ok().map(|t| {
        DateTime::<Local>::from(t)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
}

// ---------------------------------------------------------------- list

#[derive(Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Folder to list, e.g. "Downloads" or "C:\\Users\\me\\Projects".
    pub path: String,
    /// Optional glob filter on names, e.g. "*.pdf".
    pub pattern: Option<String>,
    /// Max entries to return (default 200).
    pub limit: Option<usize>,
}

pub struct FilesList;
#[async_trait]
impl TypedTool for FilesList {
    type Args = ListArgs;
    const NAME: &'static str = "files_list";
    const DESCRIPTION: &'static str =
        "List the files and folders directly inside a folder, with size and modified time.";
    fn assess(&self, a: &ListArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        ok(
            Risk::Safe,
            format!("List {}", resolve_allowed(&a.path, ctx)?.display()),
        )
    }
    async fn run(&self, a: ListArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let dir = resolve_allowed(&a.path, ctx)?;
        let matcher = a.pattern.as_deref().map(glob).transpose()?;
        let limit = a.limit.unwrap_or(200).min(2000);
        let mut entries = vec![];
        for e in std::fs::read_dir(&dir).map_err(|e| io(e, &dir))?.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if matcher.as_ref().is_some_and(|m| !m.is_match(&name)) {
                continue;
            }
            let meta = e.metadata().ok();
            let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
            entries.push(json!({
                "name": name,
                "type": if is_dir { "folder" } else { "file" },
                "size": if is_dir { None } else { meta.as_ref().map(|m| m.len()) },
                "modified": meta.as_ref().and_then(modified),
            }));
        }
        entries.sort_by(|a, b| {
            (a["type"] != "folder", a["name"].as_str())
                .cmp(&(b["type"] != "folder", b["name"].as_str()))
        });
        // Sort first, so a long folder is cut at the end and not at random.
        let total = entries.len();
        entries.truncate(limit);
        Ok(json!({"path": dir, "total": total, "entries": entries}))
    }
}

fn glob(p: &str) -> Result<globset::GlobMatcher, ToolError> {
    globset::GlobBuilder::new(p)
        .case_insensitive(true)
        .build()
        .map(|g| g.compile_matcher())
        .map_err(|e| ToolError::InvalidArgs(format!("bad pattern: {e}")))
}

// ---------------------------------------------------------------- read

#[derive(Deserialize, JsonSchema)]
pub struct ReadArgs {
    /// File to read (text files only).
    pub path: String,
    /// Where to continue in a long file: the `next_offset` of the previous call.
    #[serde(default)]
    pub offset: usize,
}

/// Decode a text file: UTF-8, or UTF-16 with a byte-order mark (older Notepad
/// and PowerShell files). `None` for binary files.
fn decode_text(bytes: &[u8]) -> Option<String> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let u: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| unit(*c)).collect();
        String::from_utf16_lossy(&u)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => Some(utf16(rest, u16::from_le_bytes)),
        [0xFE, 0xFF, rest @ ..] => Some(utf16(rest, u16::from_be_bytes)),
        [0xEF, 0xBB, 0xBF, rest @ ..] => Some(String::from_utf8_lossy(rest).into_owned()),
        b if b.contains(&0) => None,
        b => Some(String::from_utf8_lossy(b).into_owned()),
    }
}

/// The piece of `text` starting at byte `offset`, and where the next one starts.
fn text_chunk(text: &str, offset: usize) -> (&str, Option<usize>) {
    let mut start = offset.min(text.len());
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let mut end = (start + READ_CHUNK).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[start..end], (end < text.len()).then_some(end))
}

pub struct FilesRead;
#[async_trait]
impl TypedTool for FilesRead {
    type Args = ReadArgs;
    const NAME: &'static str = "files_read";
    const DESCRIPTION: &'static str = "Read a text file. Long files come in pieces: call again with offset = next_offset for more. Binary files are refused.";
    fn assess(&self, a: &ReadArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        ok(
            Risk::Safe,
            format!("Read {}", resolve_allowed(&a.path, ctx)?.display()),
        )
    }
    async fn run(&self, a: ReadArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let p = resolve_allowed(&a.path, ctx)?;
        let size = tokio::fs::metadata(&p).await.map_err(|e| io(e, &p))?.len();
        if size > MAX_FILE {
            return Err(ToolError::InvalidArgs(format!(
                "{} is too big to read ({} MB)",
                p.display(),
                size / 1_000_000
            )));
        }
        let bytes = tokio::fs::read(&p).await.map_err(|e| io(e, &p))?;
        let text = decode_text(&bytes)
            .ok_or_else(|| ToolError::InvalidArgs("this looks like a binary file".into()))?;
        let (content, next) = text_chunk(&text, a.offset);
        let mut out = json!({"path": p, "content": content, "size": size});
        if let Some(n) = next {
            out["next_offset"] = json!(n);
            out["total"] = json!(text.len());
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------- write

#[derive(Deserialize, JsonSchema)]
pub struct WriteArgs {
    /// File to create or overwrite.
    pub path: String,
    /// Text content to write (UTF-8).
    pub content: String,
    /// Append instead of replacing. Default false.
    #[serde(default)]
    pub append: bool,
    /// Must be true to replace an existing file. Default false.
    #[serde(default)]
    pub overwrite: bool,
}

pub struct FilesWrite;
#[async_trait]
impl TypedTool for FilesWrite {
    type Args = WriteArgs;
    const NAME: &'static str = "files_write";
    const DESCRIPTION: &'static str = "Save text to a file. Creates parent folders. Refuses to replace an existing file unless overwrite=true.";
    fn assess(&self, a: &WriteArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let p = resolve_allowed(&a.path, ctx)?;
        let exists = p.exists();
        if exists && !a.overwrite && !a.append {
            return Err(ToolError::InvalidArgs(format!(
                "{} already exists; set overwrite=true or append=true",
                p.display()
            )));
        }
        if p.is_dir() {
            return Err(ToolError::InvalidArgs(format!(
                "{} is a folder",
                p.display()
            )));
        }
        let verb = if a.append {
            "Append to"
        } else if exists {
            "Overwrite"
        } else {
            "Create"
        };
        let risk = if exists && !a.append {
            Risk::Dangerous
        } else {
            Risk::Normal
        };
        ok(
            risk,
            format!("{verb} {} ({} bytes)", p.display(), a.content.len()),
        )
    }
    async fn run(&self, a: WriteArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let p = resolve_allowed(&a.path, ctx)?;
        if let Some(parent) = p.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| io(e, parent))?;
        }
        if a.append {
            use tokio::io::AsyncWriteExt;
            let mut f = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
                .await
                .map_err(|e| io(e, &p))?;
            f.write_all(a.content.as_bytes())
                .await
                .map_err(|e| io(e, &p))?;
        } else {
            tokio::fs::write(&p, a.content.as_bytes())
                .await
                .map_err(|e| io(e, &p))?;
        }
        Ok(json!({"path": p, "bytes": a.content.len()}))
    }
}

// ---------------------------------------------------------------- mkdir

#[derive(Deserialize, JsonSchema)]
pub struct MkdirArgs {
    /// Folder to create (parents are created too).
    pub path: String,
}

pub struct FilesCreateFolder;
#[async_trait]
impl TypedTool for FilesCreateFolder {
    type Args = MkdirArgs;
    const NAME: &'static str = "files_create_folder";
    const DESCRIPTION: &'static str = "Create a folder (and any missing parent folders).";
    fn assess(&self, a: &MkdirArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        ok(
            Risk::Normal,
            format!("Create folder {}", resolve_allowed(&a.path, ctx)?.display()),
        )
    }
    async fn run(&self, a: MkdirArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let p = resolve_allowed(&a.path, ctx)?;
        tokio::fs::create_dir_all(&p).await.map_err(|e| io(e, &p))?;
        Ok(json!({"path": p}))
    }
}

// ---------------------------------------------------------------- move / copy

#[derive(Deserialize, JsonSchema)]
pub struct MoveArgs {
    /// Source file or folder.
    pub from: String,
    /// Destination path. If it is an existing folder, the item is placed inside it.
    pub to: String,
    /// Copy instead of move. Default false.
    #[serde(default)]
    pub copy: bool,
}

fn move_target(
    a: &MoveArgs,
    ctx: &ToolContext,
) -> Result<(std::path::PathBuf, std::path::PathBuf), ToolError> {
    let from = resolve_allowed(&a.from, ctx)?;
    if !from.exists() {
        return Err(ToolError::InvalidArgs(format!(
            "{} does not exist",
            from.display()
        )));
    }
    let mut to = resolve_allowed(&a.to, ctx)?;
    if to.is_dir() {
        to = to.join(
            from.file_name()
                .ok_or_else(|| ToolError::InvalidArgs("source has no name".into()))?,
        );
    }
    if to != from && to.starts_with(&from) {
        return Err(ToolError::InvalidArgs(
            "a folder can't be moved or copied into itself".into(),
        ));
    }
    if to.exists() {
        return Err(ToolError::InvalidArgs(format!(
            "{} already exists; choose another name",
            to.display()
        )));
    }
    Ok((from, to))
}

pub struct FilesMove;
#[async_trait]
impl TypedTool for FilesMove {
    type Args = MoveArgs;
    const NAME: &'static str = "files_move";
    const DESCRIPTION: &'static str =
        "Move, rename or copy a file or folder. Never overwrites an existing item.";
    fn assess(&self, a: &MoveArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let (from, to) = move_target(a, ctx)?;
        ok(
            Risk::Normal,
            format!(
                "{} {} → {}",
                if a.copy { "Copy" } else { "Move" },
                from.display(),
                to.display()
            ),
        )
    }
    async fn run(&self, a: MoveArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let (from, to) = move_target(&a, ctx)?;
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(e, parent))?;
        }
        let copy = a.copy;
        let (f, t) = (from.clone(), to.clone());
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            if copy {
                copy_recursive(&f, &t)
            } else {
                // Only a move to another drive needs copy + delete. Doing that
                // for other errors (a file in use) would leave two copies.
                std::fs::rename(&f, &t).or_else(|e| {
                    if e.kind() != std::io::ErrorKind::CrossesDevices {
                        return Err(e);
                    }
                    copy_recursive(&f, &t)?;
                    if f.is_dir() {
                        std::fs::remove_dir_all(&f)
                    } else {
                        std::fs::remove_file(&f)
                    }
                })
            }
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?
        .map_err(|e| io(e, &from))?;
        Ok(json!({"from": from, "to": to, "copied": a.copy}))
    }
}

fn copy_recursive(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)? {
            let e = e?;
            copy_recursive(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

// ---------------------------------------------------------------- delete

#[derive(Deserialize, JsonSchema)]
pub struct DeleteArgs {
    /// File or folder to delete. It goes to the Recycle Bin, so it can be restored.
    pub path: String,
}

pub struct FilesDelete;
#[async_trait]
impl TypedTool for FilesDelete {
    type Args = DeleteArgs;
    const NAME: &'static str = "files_delete";
    const DESCRIPTION: &'static str = "Move a file or folder to the Recycle Bin.";
    fn assess(&self, a: &DeleteArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let p = resolve_allowed(&a.path, ctx)?;
        if !p.exists() {
            return Err(ToolError::InvalidArgs(format!(
                "{} does not exist",
                p.display()
            )));
        }
        if ctx.allowed_roots.iter().any(|r| r == &p) {
            return Err(ToolError::Denied(
                "refusing to delete an entire allowed root folder".into(),
            ));
        }
        ok(
            Risk::Dangerous,
            format!("Delete {} (to Recycle Bin)", p.display()),
        )
    }
    async fn run(&self, a: DeleteArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let p = resolve_allowed(&a.path, ctx)?;
        let q = p.clone();
        tokio::task::spawn_blocking(move || trash::delete(&q))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
            .map_err(|e| {
                ToolError::Failed(anyhow::anyhow!("could not move to Recycle Bin: {e}"))
            })?;
        Ok(json!({"deleted": p, "recycle_bin": true}))
    }
}

// ---------------------------------------------------------------- search

#[derive(Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// Folder to search in, recursively. Default: the user's home folder.
    pub root: Option<String>,
    /// Glob on file names, e.g. "*.pdf" or "*invoice*". Case-insensitive.
    pub name: Option<String>,
    /// Only files containing this text (case-insensitive; text files under 2 MB).
    pub contains: Option<String>,
    /// Only items modified within the last N days.
    pub modified_within_days: Option<u32>,
    /// Max results (default 50).
    pub limit: Option<usize>,
}

/// OneDrive "online-only" file: reading it would download it.
#[cfg(windows)]
fn online_only(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    m.file_attributes() & RECALL_ON_DATA_ACCESS != 0
}
#[cfg(not(windows))]
fn online_only(_: &std::fs::Metadata) -> bool {
    false
}

pub struct FilesSearch;
#[async_trait]
impl TypedTool for FilesSearch {
    type Args = SearchArgs;
    const NAME: &'static str = "files_search";
    const DESCRIPTION: &'static str = "Find files recursively by name glob, content text and/or modification date. Skips hidden folders and node_modules.";
    fn assess(&self, a: &SearchArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        if a.name.is_none() && a.contains.is_none() && a.modified_within_days.is_none() {
            return Err(ToolError::InvalidArgs(
                "give at least one of name, contains, modified_within_days".into(),
            ));
        }
        let root = resolve_allowed(a.root.as_deref().unwrap_or("~"), ctx)?;
        ok(Risk::Safe, format!("Search {}", root.display()))
    }
    async fn run(&self, a: SearchArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let root = resolve_allowed(a.root.as_deref().unwrap_or("~"), ctx)?;
        let matcher = a.name.as_deref().map(glob).transpose()?;
        let needle = a.contains.map(|s| s.to_lowercase());
        let cutoff = a.modified_within_days.map(|d| {
            std::time::SystemTime::now() - std::time::Duration::from_secs(d as u64 * 86400)
        });
        let limit = a.limit.unwrap_or(50).min(500);
        let r = root.clone();
        let results = tokio::task::spawn_blocking(move || {
            let mut out = vec![];
            let mut scanned = 0usize;
            let walker = walkdir::WalkDir::new(&r)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    let n = e.file_name().to_string_lossy();
                    e.depth() == 0
                        || !(n.starts_with('.')
                            || n == "node_modules"
                            || n == "AppData"
                            || n == "$RECYCLE.BIN")
                });
            for e in walker.flatten() {
                scanned += 1;
                if out.len() >= limit || scanned > 300_000 {
                    break;
                }
                if !e.file_type().is_file() {
                    continue;
                }
                let name = e.file_name().to_string_lossy();
                if matcher.as_ref().is_some_and(|m| !m.is_match(name.as_ref())) {
                    continue;
                }
                let Ok(meta) = e.metadata() else { continue };
                if let Some(c) = cutoff
                    && meta.modified().map(|m| m < c).unwrap_or(true)
                {
                    continue;
                }
                if let Some(n) = &needle {
                    if meta.len() > 2_000_000 || online_only(&meta) {
                        continue;
                    }
                    let text = std::fs::read(e.path()).ok().and_then(|b| decode_text(&b));
                    if !text.is_some_and(|t| t.to_lowercase().contains(n.as_str())) {
                        continue;
                    }
                }
                out.push(
                    json!({"path": e.path(), "size": meta.len(), "modified": modified(&meta)}),
                );
            }
            (out, scanned)
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?;
        Ok(json!({"root": root, "results": results.0, "scanned": results.1}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(dir: &Path) -> ToolContext {
        ToolContext {
            allowed_roots: vec![dir.to_path_buf()],
            data_dir: dir.to_path_buf(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn write_list_move_search() {
        let tmp = tempfile::tempdir().unwrap();
        let c = ctx(tmp.path());
        let f = tmp.path().join("notes/todo.txt");
        let w = WriteArgs {
            path: f.to_string_lossy().into(),
            content: "buy milk".into(),
            append: false,
            overwrite: false,
        };
        assert_eq!(FilesWrite.assess(&w, &c).unwrap().risk, Risk::Normal);
        FilesWrite.run(w, &c).await.unwrap();

        let again = WriteArgs {
            path: f.to_string_lossy().into(),
            content: "x".into(),
            append: false,
            overwrite: false,
        };
        assert!(
            FilesWrite.assess(&again, &c).is_err(),
            "must not silently overwrite"
        );
        let ow = WriteArgs {
            overwrite: true,
            ..again
        };
        assert_eq!(FilesWrite.assess(&ow, &c).unwrap().risk, Risk::Dangerous);

        let l = FilesList
            .run(
                ListArgs {
                    path: tmp.path().join("notes").to_string_lossy().into(),
                    pattern: Some("*.TXT".into()),
                    limit: None,
                },
                &c,
            )
            .await
            .unwrap();
        assert_eq!(l["total"], 1);

        let s = FilesSearch
            .run(
                SearchArgs {
                    root: Some(tmp.path().to_string_lossy().into()),
                    name: None,
                    contains: Some("MILK".into()),
                    modified_within_days: Some(1),
                    limit: None,
                },
                &c,
            )
            .await
            .unwrap();
        assert_eq!(s["results"].as_array().unwrap().len(), 1);

        let dest = tmp.path().join("archive");
        std::fs::create_dir(&dest).unwrap();
        FilesMove
            .run(
                MoveArgs {
                    from: f.to_string_lossy().into(),
                    to: dest.to_string_lossy().into(),
                    copy: false,
                },
                &c,
            )
            .await
            .unwrap();
        assert!(dest.join("todo.txt").exists() && !f.exists());
    }

    #[tokio::test]
    async fn long_and_utf16_files_can_be_read() {
        let tmp = tempfile::tempdir().unwrap();
        let c = ctx(tmp.path());
        let read = async |name: &str, offset| {
            let path = tmp.path().join(name).to_string_lossy().into();
            FilesRead.run(ReadArgs { path, offset }, &c).await
        };
        let long = "héllo wörld\n".repeat(4000);
        std::fs::write(tmp.path().join("long.txt"), &long).unwrap();
        let (mut got, mut at) = (String::new(), Some(0));
        while let Some(o) = at {
            let v = read("long.txt", o).await.unwrap();
            assert!(v.to_string().len() < 24_000, "fits in one tool result");
            got += v["content"].as_str().unwrap();
            at = v["next_offset"].as_u64().map(|n| n as usize);
        }
        assert_eq!(got, long);

        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend("Grüße".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(tmp.path().join("notepad.txt"), utf16).unwrap();
        assert_eq!(read("notepad.txt", 0).await.unwrap()["content"], "Grüße");
        std::fs::write(tmp.path().join("app.bin"), [1u8, 0, 2]).unwrap();
        assert!(read("app.bin", 0).await.is_err());
    }

    #[tokio::test]
    async fn long_folders_are_cut_after_sorting() {
        let tmp = tempfile::tempdir().unwrap();
        for i in (0..30).rev() {
            std::fs::write(tmp.path().join(format!("f{i:02}")), "").unwrap();
        }
        let a = ListArgs {
            path: tmp.path().to_string_lossy().into(),
            pattern: None,
            limit: Some(2),
        };
        let v = FilesList.run(a, &ctx(tmp.path())).await.unwrap();
        assert_eq!(v["total"], 30);
        assert_eq!(v["entries"][1]["name"], "f01");
    }

    #[test]
    fn a_folder_cannot_go_into_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("a");
        std::fs::create_dir(&d).unwrap();
        for copy in [true, false] {
            let a = MoveArgs {
                from: d.to_string_lossy().into(),
                to: d.join("b").to_string_lossy().into(),
                copy,
            };
            assert!(FilesMove.assess(&a, &ctx(tmp.path())).is_err());
        }
    }

    #[test]
    fn delete_is_dangerous_and_root_is_protected() {
        let tmp = tempfile::tempdir().unwrap();
        let root = assistant_core::tools::paths::canonical_lenient(tmp.path()).unwrap();
        let c = ctx(&root);
        std::fs::write(root.join("a.txt"), "x").unwrap();
        let a = FilesDelete
            .assess(
                &DeleteArgs {
                    path: root.join("a.txt").to_string_lossy().into(),
                },
                &c,
            )
            .unwrap();
        assert_eq!(a.risk, Risk::Dangerous);
        assert!(
            FilesDelete
                .assess(
                    &DeleteArgs {
                        path: root.to_string_lossy().into()
                    },
                    &c
                )
                .is_err()
        );
    }

    #[test]
    fn outside_sandbox_is_denied() {
        let tmp = tempfile::tempdir().unwrap();
        let c = ctx(tmp.path());
        let r = FilesList.assess(
            &ListArgs {
                path: "/".into(),
                pattern: None,
                limit: None,
            },
            &c,
        );
        assert!(matches!(r, Err(ToolError::Denied(_))));
    }
}
