//! Process tools: list, open (apps, files, URLs), and terminate.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

pub fn register(r: &mut ToolRegistry) {
    r.register(ProcessList)
        .register(AppOpen)
        .register(ProcessKill);
}

/// Processes WinAssist will never terminate: killing them crashes or logs out Windows.
const PROTECTED: &[&str] = &[
    "system",
    "idle",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "memcompression",
    "secure system",
    "msmpeng.exe",
    "sihost.exe",
    "ctfmon.exe",
];

/// Programs that run arbitrary code from their arguments.
const INTERPRETERS: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "regsvr32",
    "bash",
    "wsl",
    "python",
    "pythonw",
    "py",
    "node",
    "msiexec",
    "reg",
    "schtasks",
    "bitsadmin",
    "certutil",
    "wmic",
    "sc",
    "net",
];
const SCRIPT_EXTS: &[&str] = &[
    "bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta", "msi", "scr", "lnk", "reg",
];

/// Refresh processes only (not threads, which Linux would otherwise list too).
fn refresh(s: &mut System) {
    s.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::everything().without_tasks(),
    );
}

fn snapshot() -> Result<System, ToolError> {
    let mut s = System::new()
        .map_err(|e| ToolError::Failed(anyhow::anyhow!("cannot read process list: {e:?}")))?;
    refresh(&mut s);
    Ok(s)
}

// ---------------------------------------------------------------- list

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    Memory,
    Cpu,
    Name,
}

#[derive(Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Only processes whose name contains this text (case-insensitive).
    pub name: Option<String>,
    /// Sort order (default memory).
    pub sort_by: Option<SortBy>,
    /// Max results (default 25).
    pub limit: Option<usize>,
}

pub struct ProcessList;
#[async_trait]
impl TypedTool for ProcessList {
    type Args = ListArgs;
    const NAME: &'static str = "process_list";
    const DESCRIPTION: &'static str = "List running processes with PID, memory (MB) and CPU %.";
    fn assess(&self, _: &ListArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List running processes".into(),
        })
    }
    async fn run(&self, a: ListArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let rows = tokio::task::spawn_blocking(move || {
            let mut s = snapshot()?;
            // CPU usage needs two samples.
            std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
            refresh(&mut s);
            let filter = a.name.map(|n| n.to_lowercase());
            let mut rows: Vec<(String, u32, f64, f32)> = s
                .processes()
                .iter()
                .map(|(pid, p)| {
                    (
                        p.name().to_string_lossy().to_string(),
                        pid.as_u32(),
                        p.memory() as f64 / 1_048_576.0,
                        p.cpu_usage(),
                    )
                })
                .filter(|r| {
                    filter
                        .as_ref()
                        .is_none_or(|f| r.0.to_lowercase().contains(f))
                })
                .collect();
            match a.sort_by.unwrap_or(SortBy::Memory) {
                SortBy::Memory => rows.sort_by(|x, y| y.2.total_cmp(&x.2)),
                SortBy::Cpu => rows.sort_by(|x, y| y.3.total_cmp(&x.3)),
                SortBy::Name => rows.sort_by_key(|x| x.0.to_lowercase()),
            }
            let total = rows.len();
            rows.truncate(a.limit.unwrap_or(25).min(300));
            Ok::<_, ToolError>((rows, total))
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))??;
        let list: Vec<Value> = rows
            .0
            .into_iter()
            .map(|(n, pid, mb, cpu)| json!({"name": n, "pid": pid, "memory_mb": (mb * 10.0).round() / 10.0, "cpu_percent": (f64::from(cpu) * 10.0).round() / 10.0}))
            .collect();
        Ok(json!({"total": rows.1, "processes": list}))
    }
}

// ---------------------------------------------------------------- open

#[derive(Deserialize, JsonSchema)]
pub struct OpenArgs {
    /// What to open: an app name ("notepad", "chrome", "code"), a full program
    /// path, a file or folder path, or a URL.
    pub target: String,
    /// Command-line arguments. Leave empty unless really needed.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory for the program.
    pub working_dir: Option<String>,
}

fn stem_lower(target: &str) -> (String, String) {
    // Normalise separators so Windows paths parse the same on every OS.
    let t = target.trim_matches('"').replace('\\', "/");
    let p = std::path::Path::new(&t);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    (stem, ext)
}

/// Opening an app or document is easy to undo; anything that can run arbitrary
/// code from its arguments is not.
pub fn open_risk(a: &OpenArgs) -> Risk {
    let t = a.target.trim().to_lowercase();
    if t.starts_with("https://") || t.starts_with("http://") {
        return if a.args.is_empty() {
            Risk::Normal
        } else {
            Risk::Dangerous
        };
    }
    let (stem, ext) = stem_lower(&t);
    if !a.args.is_empty()
        || INTERPRETERS.contains(&stem.as_str())
        || SCRIPT_EXTS.contains(&ext.as_str())
        || t.contains("://")
    {
        Risk::Dangerous
    } else {
        Risk::Normal
    }
}

pub struct AppOpen;
#[async_trait]
impl TypedTool for AppOpen {
    type Args = OpenArgs;
    const NAME: &'static str = "app_open";
    const DESCRIPTION: &'static str = "Start a program or open a file, folder or URL with its default app (like double-clicking it).";
    fn assess(&self, a: &OpenArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        if a.target.trim().is_empty() {
            return Err(ToolError::InvalidArgs("target is empty".into()));
        }
        let args = if a.args.is_empty() {
            String::new()
        } else {
            format!(" with arguments {:?}", a.args)
        };
        Ok(Assessment {
            risk: open_risk(a),
            summary: format!("Open {}{args}", a.target),
        })
    }
    async fn run(&self, a: OpenArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let target = expand_target(&a.target);
        let wd = a
            .working_dir
            .as_deref()
            .map(assistant_core::tools::paths::resolve)
            .transpose()?;
        let pid =
            tokio::task::spawn_blocking(move || platform::open(&target, &a.args, wd.as_deref()))
                .await
                .map_err(|e| ToolError::Failed(e.into()))??;
        Ok(json!({"opened": a.target, "pid": pid}))
    }
}

/// Let the model use folder aliases ("Downloads\\report.pdf") for files too.
fn expand_target(t: &str) -> String {
    let lower = t.to_lowercase();
    if lower.contains("://")
        || !(t.contains('/') || t.contains('\\') || t.starts_with('~') || t.starts_with('%'))
    {
        return t.to_string();
    }
    assistant_core::tools::paths::resolve(t)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| t.to_string())
}

/// Open a URI or file with its default handler (used for `ms-settings:` pages).
#[cfg(windows)]
pub fn shell_open(target: &str) -> Result<(), ToolError> {
    platform::open(target, &[], None).map(|_| ())
}

#[cfg(windows)]
mod platform {
    use super::ToolError;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::GetProcessId;
    use windows::Win32::UI::Shell::{
        SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }

    /// ShellExecuteEx resolves App Paths ("chrome", "winword"), file associations and URLs.
    pub fn open(
        target: &str,
        args: &[String],
        wd: Option<&std::path::Path>,
    ) -> Result<Option<u32>, ToolError> {
        let file = wide(target);
        let params = wide(&crate::winargs::join(args));
        let dir = wd.map(|d| wide(&d.to_string_lossy()));
        let verb = wide("open");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(params.as_ptr()),
            lpDirectory: dir
                .as_ref()
                .map(|d| PCWSTR(d.as_ptr()))
                .unwrap_or(PCWSTR::null()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| {
            ToolError::Failed(anyhow::anyhow!(
                "could not open '{target}': {}",
                e.message()
            ))
        })?;
        let mut pid = None;
        if !info.hProcess.is_invalid() {
            unsafe {
                let p = GetProcessId(info.hProcess);
                if p != 0 {
                    pid = Some(p);
                }
                let _ = CloseHandle(info.hProcess);
            }
        }
        Ok(pid)
    }
}

#[cfg(not(windows))]
mod platform {
    use super::ToolError;
    /// Development fallback so the agent can be exercised on Linux/macOS.
    pub fn open(
        target: &str,
        args: &[String],
        wd: Option<&std::path::Path>,
    ) -> Result<Option<u32>, ToolError> {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let is_program = args.is_empty() && which(target).is_none();
        let mut cmd = if is_program {
            std::process::Command::new(opener)
        } else {
            std::process::Command::new(target)
        };
        if is_program {
            cmd.arg(target);
        } else {
            cmd.args(args);
        }
        if let Some(d) = wd {
            cmd.current_dir(d);
        }
        let child = cmd
            .spawn()
            .map_err(|e| ToolError::Failed(anyhow::anyhow!("could not open '{target}': {e}")))?;
        Ok(Some(child.id()))
    }
    fn which(name: &str) -> Option<std::path::PathBuf> {
        std::env::var_os("PATH").and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join(name))
                .find(|p| p.is_file())
        })
    }
}

// ---------------------------------------------------------------- kill

#[derive(Deserialize, JsonSchema)]
pub struct KillArgs {
    /// Process ID to end. Give either pid or name.
    pub pid: Option<u32>,
    /// Process name, e.g. "chrome.exe" or "chrome". Ends every process with that name.
    pub name: Option<String>,
}

fn targets(a: &KillArgs) -> Result<Vec<(u32, String)>, ToolError> {
    let s = snapshot()?;
    let me = std::process::id();
    let found: Vec<(u32, String)> = match (&a.pid, &a.name) {
        (Some(pid), _) => s
            .process(Pid::from_u32(*pid))
            .map(|p| vec![(*pid, p.name().to_string_lossy().to_string())])
            .ok_or_else(|| ToolError::InvalidArgs(format!("no process with PID {pid}")))?,
        (None, Some(name)) => {
            let n = name.to_lowercase();
            let n_exe = if n.ends_with(".exe") {
                n.clone()
            } else {
                format!("{n}.exe")
            };
            s.processes()
                .iter()
                .filter(|(_, p)| {
                    let pn = p.name().to_string_lossy().to_lowercase();
                    pn == n || pn == n_exe
                })
                .map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().to_string()))
                .collect()
        }
        (None, None) => return Err(ToolError::InvalidArgs("give pid or name".into())),
    };
    if found.is_empty() {
        return Err(ToolError::InvalidArgs(
            "no matching process is running".into(),
        ));
    }
    for (pid, name) in &found {
        if *pid == me || *pid <= 4 || PROTECTED.contains(&name.to_lowercase().as_str()) {
            return Err(ToolError::Denied(format!(
                "{name} (PID {pid}) is a protected system process"
            )));
        }
    }
    Ok(found)
}

pub struct ProcessKill;
#[async_trait]
impl TypedTool for ProcessKill {
    type Args = KillArgs;
    const NAME: &'static str = "process_kill";
    const DESCRIPTION: &'static str =
        "Force-end a process by PID or by name. Unsaved work in it is lost.";
    fn assess(&self, a: &KillArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let t = targets(a)?;
        let names: Vec<String> = t
            .iter()
            .take(5)
            .map(|(p, n)| format!("{n} (PID {p})"))
            .collect();
        let more = if t.len() > 5 {
            format!(" and {} more", t.len() - 5)
        } else {
            String::new()
        };
        Ok(Assessment {
            risk: Risk::Dangerous,
            summary: format!("End {}{more}", names.join(", ")),
        })
    }
    async fn run(&self, a: KillArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let t = targets(&a)?;
        let s = snapshot()?;
        let mut ended = vec![];
        let mut failed = vec![];
        for (pid, name) in t {
            match s.process(Pid::from_u32(pid)) {
                Some(p) if p.kill() => ended.push(json!({"pid": pid, "name": name})),
                _ => failed.push(json!({"pid": pid, "name": name})),
            }
        }
        Ok(json!({"ended": ended, "failed": failed}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn o(t: &str, args: &[&str]) -> OpenArgs {
        OpenArgs {
            target: t.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            working_dir: None,
        }
    }
    #[test]
    fn risk_classification() {
        assert_eq!(open_risk(&o("notepad", &[])), Risk::Normal);
        assert_eq!(open_risk(&o("https://example.com", &[])), Risk::Normal);
        assert_eq!(open_risk(&o("C:\\x\\report.pdf", &[])), Risk::Normal);
        assert_eq!(open_risk(&o("powershell", &[])), Risk::Dangerous);
        assert_eq!(
            open_risk(&o("C:\\Windows\\System32\\cmd.exe", &[])),
            Risk::Dangerous
        );
        assert_eq!(open_risk(&o("notepad", &["x.txt"])), Risk::Dangerous);
        assert_eq!(open_risk(&o("evil.bat", &[])), Risk::Dangerous);
    }
    #[test]
    fn cannot_kill_self_or_protected() {
        let me = std::process::id();
        assert!(matches!(
            targets(&KillArgs {
                pid: Some(me),
                name: None
            }),
            Err(ToolError::Denied(_))
        ));
        assert!(
            targets(&KillArgs {
                pid: None,
                name: None
            })
            .is_err()
        );
    }
    #[tokio::test]
    async fn lists_processes() {
        let v = ProcessList
            .run(
                ListArgs {
                    name: None,
                    sort_by: Some(SortBy::Name),
                    limit: Some(5),
                },
                &ToolContext::default(),
            )
            .await
            .unwrap();
        assert!(v["total"].as_u64().unwrap() > 0);
    }
}
