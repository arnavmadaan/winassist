//! Windows Task Scheduler tools.
//!
//! Tasks are registered with `schtasks.exe /Create /XML`, using a task
//! definition generated here. XML avoids the locale-dependent date formats of
//! `schtasks /SD /ST`. Every task WinAssist creates lives in the `\WinAssist\`
//! folder, and list/delete/run only ever touch that folder, so the model cannot
//! tamper with system or third-party tasks.

use crate::winargs;
use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use chrono::NaiveDateTime;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const FOLDER: &str = r"\WinAssist\";

pub fn register(r: &mut ToolRegistry) {
    r.register(ScheduleCreate)
        .register(ScheduleList)
        .register(ScheduleDelete)
        .register(ScheduleRun);
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
pub enum Day {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    /// Run once at a local date-time (ISO 8601).
    Once { at: String },
    /// Run every N days (default 1) starting at a local date-time.
    Daily { at: String, every_days: Option<u32> },
    /// Run on the given weekdays at the time of `at` (local ISO 8601 date-time; the date is the first possible run).
    Weekly { at: String, days: Vec<Day> },
    /// Run when the current user signs in to Windows.
    AtLogon,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateArgs {
    /// Short task name: letters, digits, spaces, '-', '_' or '.'. Max 60 characters.
    pub name: String,
    /// Program to run, preferably a full path (e.g. "C:\\Windows\\System32\\notepad.exe").
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub working_dir: Option<String>,
    pub trigger: Trigger,
    /// Optional human description.
    pub description: Option<String>,
}

pub fn validate_name(name: &str) -> Result<(), ToolError> {
    let ok = !name.trim().is_empty()
        && name.len() <= 60
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        && !name.starts_with('.');
    if ok {
        Ok(())
    } else {
        Err(ToolError::InvalidArgs(format!(
            "invalid task name '{name}'"
        )))
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn parse_at(s: &str) -> Result<NaiveDateTime, ToolError> {
    crate::alarms::parse_time(s, chrono::Local::now().naive_local())
}

fn trigger_xml(t: &Trigger, user: &str) -> Result<String, ToolError> {
    let fmt = |d: NaiveDateTime| d.format("%Y-%m-%dT%H:%M:%S").to_string();
    Ok(match t {
        Trigger::Once { at } => format!(
            "<TimeTrigger><StartBoundary>{}</StartBoundary><Enabled>true</Enabled></TimeTrigger>",
            fmt(parse_at(at)?)
        ),
        Trigger::Daily { at, every_days } => {
            let n = every_days.unwrap_or(1).clamp(1, 365);
            format!(
                "<CalendarTrigger><StartBoundary>{}</StartBoundary><Enabled>true</Enabled><ScheduleByDay><DaysInterval>{n}</DaysInterval></ScheduleByDay></CalendarTrigger>",
                fmt(parse_at(at)?)
            )
        }
        Trigger::Weekly { at, days } => {
            if days.is_empty() {
                return Err(ToolError::InvalidArgs(
                    "weekly trigger needs at least one day".into(),
                ));
            }
            let d: String = days.iter().map(|d| format!("<{d:?} />")).collect();
            format!(
                "<CalendarTrigger><StartBoundary>{}</StartBoundary><Enabled>true</Enabled><ScheduleByWeek><DaysOfWeek>{d}</DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek></CalendarTrigger>",
                fmt(parse_at(at)?)
            )
        }
        Trigger::AtLogon => format!(
            "<LogonTrigger><Enabled>true</Enabled><UserId>{}</UserId></LogonTrigger>",
            xml_escape(user)
        ),
    })
}

/// Build a Task Scheduler 1.2 task definition. Runs as the current user, not elevated.
pub fn task_xml(a: &CreateArgs, user: &str) -> Result<String, ToolError> {
    validate_name(&a.name)?;
    if a.program.trim().is_empty() {
        return Err(ToolError::InvalidArgs("program is empty".into()));
    }
    let trigger = trigger_xml(&a.trigger, user)?;
    let desc = xml_escape(
        format!(
            "Created by WinAssist. {}",
            a.description.as_deref().unwrap_or("")
        )
        .trim(),
    );
    let args = if a.args.is_empty() {
        String::new()
    } else {
        format!(
            "<Arguments>{}</Arguments>",
            xml_escape(&winargs::join(&a.args))
        )
    };
    let wd = a
        .working_dir
        .as_deref()
        .map(|w| format!("<WorkingDirectory>{}</WorkingDirectory>", xml_escape(w)))
        .unwrap_or_default();
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>WinAssist</Author><Description>{desc}</Description></RegistrationInfo>
  <Triggers>{trigger}</Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT72H</ExecutionTimeLimit>
    <Enabled>true</Enabled>
  </Settings>
  <Actions Context="Author"><Exec><Command>{cmd}</Command>{args}{wd}</Exec></Actions>
</Task>
"#,
        user = xml_escape(user),
        cmd = xml_escape(a.program.trim()),
    ))
}

fn current_user() -> String {
    match (std::env::var("USERDOMAIN"), std::env::var("USERNAME")) {
        (Ok(d), Ok(u)) => format!("{d}\\{u}"),
        (_, Ok(u)) => u,
        _ => std::env::var("USER").unwrap_or_default(),
    }
}

/// Parse `schtasks /Query /FO CSV /NH` output, keeping only our folder.
pub fn parse_query_csv(out: &str) -> Vec<Value> {
    let mut v = vec![];
    for line in out.lines() {
        let fields = split_csv(line);
        if fields.len() < 3 {
            continue;
        }
        if let Some(name) = fields[0].strip_prefix(FOLDER)
            && !v.iter().any(|x: &Value| x["name"] == name)
        {
            v.push(json!({"name": name, "next_run": fields[1], "status": fields[2]}));
        }
    }
    v
}

fn split_csv(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

#[cfg(windows)]
async fn schtasks(args: &[&str]) -> Result<String, ToolError> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = tokio::process::Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .await
        .map_err(|e| ToolError::Failed(anyhow::anyhow!("could not run schtasks: {e}")))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(ToolError::Failed(anyhow::anyhow!(
            "schtasks failed: {}",
            err.trim()
        )));
    }
    Ok(stdout)
}

#[cfg(not(windows))]
async fn schtasks(_: &[&str]) -> Result<String, ToolError> {
    Err(ToolError::Unsupported(
        "Windows Task Scheduler is only available on Windows".into(),
    ))
}

fn full_name(name: &str) -> String {
    format!("{FOLDER}{name}")
}

pub struct ScheduleCreate;
#[async_trait]
impl TypedTool for ScheduleCreate {
    type Args = CreateArgs;
    const NAME: &'static str = "schedule_create";
    const DESCRIPTION: &'static str = "Create a Windows Task Scheduler job that runs a program on a schedule, even when WinAssist is closed. \
Use alarm_set for simple reminders instead.";
    fn assess(&self, a: &CreateArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        task_xml(a, &current_user())?;
        if let Trigger::Once { at } = &a.trigger
            && parse_at(at)? <= chrono::Local::now().naive_local()
        {
            return Err(ToolError::InvalidArgs(format!("{at} is in the past")));
        }
        let args = if a.args.is_empty() {
            String::new()
        } else {
            format!(" {}", winargs::join(&a.args))
        };
        Ok(Assessment {
            risk: Risk::Dangerous,
            summary: format!(
                "Schedule '{}': run {}{args} ({:?})",
                a.name, a.program, a.trigger
            ),
        })
    }
    async fn run(&self, a: CreateArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let xml = task_xml(&a, &current_user())?;
        // schtasks expects UTF-16 LE with BOM to match the XML declaration.
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(xml.encode_utf16().flat_map(|u| u.to_le_bytes()));
        let dir = if ctx.data_dir.as_os_str().is_empty() {
            std::env::temp_dir()
        } else {
            ctx.data_dir.clone()
        };
        let file = dir.join(format!("task-{}.xml", uuid::Uuid::new_v4().simple()));
        tokio::fs::create_dir_all(&dir).await.ok();
        tokio::fs::write(&file, bytes)
            .await
            .map_err(|e| ToolError::Failed(e.into()))?;
        let name = full_name(&a.name);
        let result = schtasks(&[
            "/Create",
            "/TN",
            &name,
            "/XML",
            &file.to_string_lossy(),
            "/F",
        ])
        .await;
        let _ = tokio::fs::remove_file(&file).await;
        result?;
        Ok(json!({"created": name}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct ScheduleList;
#[async_trait]
impl TypedTool for ScheduleList {
    type Args = NoArgs;
    const NAME: &'static str = "schedule_list";
    const DESCRIPTION: &'static str =
        "List the scheduled tasks WinAssist created, with next run time and status.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List WinAssist scheduled tasks".into(),
        })
    }
    async fn run(&self, _: NoArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let out = schtasks(&["/Query", "/FO", "CSV", "/NH"]).await?;
        Ok(json!({"tasks": parse_query_csv(&out)}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct NameArgs {
    /// Task name as shown by schedule_list.
    pub name: String,
}

pub struct ScheduleDelete;
#[async_trait]
impl TypedTool for ScheduleDelete {
    type Args = NameArgs;
    const NAME: &'static str = "schedule_delete";
    const DESCRIPTION: &'static str = "Delete a scheduled task that WinAssist created.";
    fn assess(&self, a: &NameArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        validate_name(&a.name)?;
        Ok(Assessment {
            risk: Risk::Dangerous,
            summary: format!("Delete scheduled task '{}'", a.name),
        })
    }
    async fn run(&self, a: NameArgs, _: &ToolContext) -> Result<Value, ToolError> {
        validate_name(&a.name)?;
        schtasks(&["/Delete", "/TN", &full_name(&a.name), "/F"]).await?;
        Ok(json!({"deleted": a.name}))
    }
}

pub struct ScheduleRun;
#[async_trait]
impl TypedTool for ScheduleRun {
    type Args = NameArgs;
    const NAME: &'static str = "schedule_run_now";
    const DESCRIPTION: &'static str = "Run a WinAssist scheduled task immediately.";
    fn assess(&self, a: &NameArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        validate_name(&a.name)?;
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Run scheduled task '{}' now", a.name),
        })
    }
    async fn run(&self, a: NameArgs, _: &ToolContext) -> Result<Value, ToolError> {
        validate_name(&a.name)?;
        schtasks(&["/Run", "/TN", &full_name(&a.name)]).await?;
        Ok(json!({"started": a.name}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(trigger: Trigger) -> CreateArgs {
        CreateArgs {
            name: "Backup notes".into(),
            program: r"C:\Program Files\App\app.exe".into(),
            args: vec!["--out".into(), r"C:\My Docs\x".into()],
            working_dir: None,
            trigger,
            description: Some("a < b & c".into()),
        }
    }

    #[test]
    fn xml_for_each_trigger() {
        let x = task_xml(
            &args(Trigger::Once {
                at: "2026-12-20T09:00:00".into(),
            }),
            r"PC\arnav",
        )
        .unwrap();
        assert!(x.contains("<StartBoundary>2026-12-20T09:00:00</StartBoundary>"));
        assert!(x.contains("a &lt; b &amp; c"));
        assert!(x.contains(r#"<Arguments>--out &quot;C:\My Docs\x&quot;</Arguments>"#));
        assert!(x.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        let w = task_xml(
            &args(Trigger::Weekly {
                at: "2026-12-21T08:30".into(),
                days: vec![Day::Monday, Day::Friday],
            }),
            "u",
        )
        .unwrap();
        assert!(w.contains("<Monday /><Friday />"));
        let d = task_xml(
            &args(Trigger::Daily {
                at: "2026-12-21T08:30".into(),
                every_days: Some(2),
            }),
            "u",
        )
        .unwrap();
        assert!(d.contains("<DaysInterval>2</DaysInterval>"));
        assert!(
            task_xml(&args(Trigger::AtLogon), "u")
                .unwrap()
                .contains("<LogonTrigger>")
        );
        assert!(
            task_xml(
                &args(Trigger::Weekly {
                    at: "2026-12-21T08:30".into(),
                    days: vec![]
                }),
                "u"
            )
            .is_err()
        );
    }

    #[test]
    fn names_are_restricted() {
        assert!(validate_name("Daily backup_2.0").is_ok());
        assert!(validate_name(r"..\Microsoft\Windows\Defrag").is_err());
        assert!(validate_name("").is_err());
        assert!(validate_name("a/b").is_err());
    }

    #[test]
    fn only_our_folder_is_listed() {
        let out = "\"\\Microsoft\\Windows\\Defrag\\ScheduledDefrag\",\"N/A\",\"Ready\"\r\n\"\\WinAssist\\Backup\",\"12/20/2026 9:00:00 AM\",\"Ready\"\r\n";
        let v = parse_query_csv(out);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["name"], "Backup");
    }

    #[test]
    fn deserializes_model_style_args() {
        let a: CreateArgs = serde_json::from_value(json!({
            "name": "x", "program": "notepad.exe",
            "trigger": {"type": "weekly", "at": "2026-12-21T08:00:00", "days": ["Monday"]}
        }))
        .unwrap();
        assert!(matches!(a.trigger, Trigger::Weekly { .. }));
    }
}
