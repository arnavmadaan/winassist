//! Path resolution and the folder sandbox shared by all file tools.
//!
//! The model may say `~/Downloads/a.pdf`, `Downloads\a.pdf`, `%USERPROFILE%\a.pdf`
//! or a full path. Everything is resolved to an absolute path and then checked
//! against [`ToolContext::allowed_roots`](super::ToolContext). Symlinks and `..`
//! are resolved through the nearest existing ancestor so they cannot be used to
//! escape the sandbox.

use super::{ToolContext, ToolError};
use std::path::{Component, Path, PathBuf};

/// Well-known folder aliases the model can use as the first path component.
pub fn known_folder(name: &str) -> Option<PathBuf> {
    match name.to_ascii_lowercase().as_str() {
        "~" | "home" => dirs::home_dir(),
        "desktop" => dirs::desktop_dir(),
        "documents" | "docs" => dirs::document_dir(),
        "downloads" => dirs::download_dir(),
        "pictures" => dirs::picture_dir(),
        "music" => dirs::audio_dir(),
        "videos" => dirs::video_dir(),
        _ => None,
    }
}

/// Expand `%VAR%` (Windows style) and `$VAR`-free text. Unknown vars are left as-is.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let var = &after[..end];
                out.push_str(&rest[..start]);
                match std::env::var(var) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => out.push_str(&rest[start..start + end + 2]),
                }
                rest = &after[end + 1..];
            }
            _ => break,
        }
    }
    out.push_str(rest);
    out
}

/// Turn whatever the model gave us into an absolute path (no sandbox check yet).
pub fn resolve(input: &str) -> Result<PathBuf, ToolError> {
    let s = expand_env(input.trim().trim_matches('"'));
    if s.is_empty() {
        return Err(ToolError::InvalidArgs("empty path".into()));
    }
    let normalized = s.replace('\\', "/");
    let mut parts = normalized.splitn(2, '/');
    let first = parts.next().unwrap_or_default();
    let rest = parts.next().unwrap_or_default();
    let p = Path::new(&s);
    if p.is_absolute() || looks_like_windows_absolute(&s) {
        return Ok(PathBuf::from(s));
    }
    if let Some(base) = known_folder(first) {
        return Ok(if rest.is_empty() {
            base
        } else {
            base.join(rest)
        });
    }
    let home =
        dirs::home_dir().ok_or_else(|| ToolError::Failed(anyhow::anyhow!("no home folder")))?;
    Ok(home.join(&s))
}

fn looks_like_windows_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
        || s.starts_with("\\\\")
}

/// Resolve symlinks/`..` via the deepest existing ancestor; the non-existing tail
/// must not contain `..`.
pub fn canonical_lenient(p: &Path) -> Result<PathBuf, ToolError> {
    let mut existing = p.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = vec![];
    while !existing.exists() {
        match (existing.file_name(), existing.parent()) {
            (Some(name), Some(parent)) => {
                tail.push(name.to_os_string());
                existing = parent.to_path_buf();
            }
            _ => break,
        }
    }
    if p.components().any(|c| matches!(c, Component::ParentDir)) && !tail.is_empty() {
        // `..` inside a path that doesn't fully exist: refuse rather than guess.
        return Err(ToolError::InvalidArgs(
            "'..' is not allowed in paths that do not exist yet".into(),
        ));
    }
    let mut base = existing.canonicalize().map_err(|e| {
        ToolError::Failed(anyhow::anyhow!(
            "cannot resolve {}: {e}",
            existing.display()
        ))
    })?;
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    Ok(strip_verbatim(base))
}

/// `std::fs::canonicalize` on Windows returns `\\?\C:\...`; show users the normal form.
fn strip_verbatim(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\")
        && !rest.starts_with("UNC\\")
    {
        return PathBuf::from(rest);
    }
    p
}

fn starts_with_ci(p: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        let p = p.to_string_lossy().to_lowercase();
        let r = root.to_string_lossy().to_lowercase();
        let r = r.trim_end_matches(['\\', '/']);
        p == r || p.starts_with(&format!("{r}\\")) || p.starts_with(&format!("{r}/"))
    } else {
        p.starts_with(root)
    }
}

/// Resolve and enforce the sandbox. Returns the canonical absolute path.
pub fn resolve_allowed(input: &str, ctx: &ToolContext) -> Result<PathBuf, ToolError> {
    let abs = canonical_lenient(&resolve(input)?)?;
    if ctx.allowed_roots.is_empty() {
        return Ok(abs);
    }
    for root in &ctx.allowed_roots {
        let root = canonical_lenient(root).unwrap_or_else(|_| root.clone());
        if starts_with_ci(&abs, &root) {
            return Ok(abs);
        }
    }
    Err(ToolError::Denied(format!(
        "{} is outside the folders WinAssist may access. The user can add folders in Settings → Allowed folders.",
        abs.display()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_expansion() {
        unsafe { std::env::set_var("WA_TEST_VAR", "xyz") };
        assert_eq!(expand_env("%WA_TEST_VAR%/a"), "xyz/a");
        assert_eq!(expand_env("100%"), "100%");
        assert_eq!(expand_env("%NOPE_NOT_SET%/a"), "%NOPE_NOT_SET%/a");
    }

    #[test]
    fn sandbox_blocks_escape() {
        let root = std::env::temp_dir().join(format!("wa-sbx-{}", std::process::id()));
        std::fs::create_dir_all(root.join("inside")).unwrap();
        let ctx = ToolContext {
            allowed_roots: vec![root.clone()],
            ..Default::default()
        };
        let ok = resolve_allowed(root.join("inside/new.txt").to_str().unwrap(), &ctx).unwrap();
        assert!(ok.ends_with("new.txt"));
        let esc = root.join("inside/../../etc");
        assert!(resolve_allowed(esc.to_str().unwrap(), &ctx).is_err());
        assert!(resolve_allowed("/", &ctx).is_err());
        assert!(resolve_allowed(root.join("nope/../x").to_str().unwrap(), &ctx).is_err());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn windows_absolute_detection() {
        assert!(looks_like_windows_absolute(r"C:\Users"));
        assert!(looks_like_windows_absolute(r"\\server\share"));
        assert!(!looks_like_windows_absolute("Downloads"));
    }
}
