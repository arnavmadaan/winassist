//! Alarms and reminders.
//!
//! Stored in `alarms.json` in the app data folder and fired by an in-process
//! scheduler while WinAssist runs (it lives in the tray, so that is "always" in
//! practice). Alarms missed while the app was closed fire once on next start,
//! marked as missed. For jobs that must run even when WinAssist is closed, the
//! model should use the Task Scheduler tools instead.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use chrono::{Datelike, Duration, Local, NaiveDateTime, NaiveTime, Weekday};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AlarmKind {
    /// Rings with sound until dismissed.
    Alarm,
    /// A quiet notification.
    Reminder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Once,
    Daily,
    /// Monday to Friday.
    Weekdays,
    Weekly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    pub id: String,
    pub label: String,
    pub kind: AlarmKind,
    pub repeat: Repeat,
    /// Next time it fires, local wall-clock time.
    pub next: NaiveDateTime,
    /// Set when the alarm fires late because WinAssist wasn't running.
    #[serde(default)]
    pub missed: bool,
}

impl Alarm {
    /// The first occurrence strictly after `now`, or None for a finished one-off.
    fn following(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        if self.repeat == Repeat::Once {
            return None;
        }
        let mut t = self.next;
        loop {
            t = match self.repeat {
                Repeat::Once => unreachable!(),
                Repeat::Daily => t + Duration::days(1),
                Repeat::Weekly => t + Duration::weeks(1),
                Repeat::Weekdays => {
                    let mut n = t + Duration::days(1);
                    while matches!(n.weekday(), Weekday::Sat | Weekday::Sun) {
                        n += Duration::days(1);
                    }
                    n
                }
            };
            if t > now {
                return Some(t);
            }
        }
    }
}

pub struct AlarmStore {
    path: PathBuf,
    alarms: Mutex<Vec<Alarm>>,
    changed: Notify,
}

impl AlarmStore {
    pub fn open(path: PathBuf) -> Arc<Self> {
        let alarms = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Arc::new(Self {
            path,
            alarms: Mutex::new(alarms),
            changed: Notify::new(),
        })
    }

    pub fn list(&self) -> Vec<Alarm> {
        let mut v = self.alarms.lock().unwrap().clone();
        v.sort_by_key(|a| a.next);
        v
    }

    pub fn add(&self, mut a: Alarm) -> Alarm {
        a.id = new_id(&self.alarms.lock().unwrap());
        self.alarms.lock().unwrap().push(a.clone());
        self.persist();
        a
    }

    pub fn cancel(&self, id: &str) -> Option<Alarm> {
        let mut v = self.alarms.lock().unwrap();
        let i = v.iter().position(|a| a.id.eq_ignore_ascii_case(id))?;
        let a = v.remove(i);
        drop(v);
        self.persist();
        Some(a)
    }

    /// Snooze: re-add a fired alarm `minutes` from now as a one-off.
    pub fn snooze(&self, a: &Alarm, minutes: i64) -> Alarm {
        self.add(Alarm {
            id: String::new(),
            label: a.label.clone(),
            kind: a.kind,
            repeat: Repeat::Once,
            next: Local::now().naive_local() + Duration::minutes(minutes),
            missed: false,
        })
    }

    /// Remove/reschedule everything due at `now` and return what fired.
    pub fn take_due(&self, now: NaiveDateTime) -> Vec<Alarm> {
        let mut v = self.alarms.lock().unwrap();
        let mut fired = vec![];
        let mut keep = vec![];
        for a in v.drain(..) {
            if a.next <= now {
                let mut f = a.clone();
                f.missed = now - a.next > Duration::minutes(2);
                fired.push(f);
                if let Some(n) = a.following(now) {
                    keep.push(Alarm { next: n, ..a });
                }
            } else {
                keep.push(a);
            }
        }
        *v = keep;
        drop(v);
        if !fired.is_empty() {
            self.persist();
        }
        fired
    }

    fn next_time(&self) -> Option<NaiveDateTime> {
        self.alarms.lock().unwrap().iter().map(|a| a.next).min()
    }

    fn persist(&self) {
        let data = serde_json::to_string_pretty(&*self.alarms.lock().unwrap()).unwrap_or_default();
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&self.path, data) {
            tracing::error!("saving alarms: {e}");
        }
        self.changed.notify_one();
    }

    /// Fire alarms forever. Wakes at the next due time, when alarms change, and
    /// at least every 30 s (so sleep/hibernate and clock changes are handled).
    pub async fn run(self: Arc<Self>, on_fire: impl Fn(Alarm) + Send + Sync + 'static) {
        loop {
            let now = Local::now().naive_local();
            for a in self.take_due(now) {
                on_fire(a);
            }
            let wait = self
                .next_time()
                .map(|t| {
                    (t - Local::now().naive_local())
                        .to_std()
                        .unwrap_or_default()
                })
                .unwrap_or(std::time::Duration::from_secs(30))
                .min(std::time::Duration::from_secs(30));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.changed.notified() => {}
            }
        }
    }
}

fn new_id(existing: &[Alarm]) -> String {
    loop {
        let id = uuid::Uuid::new_v4().simple().to_string()[..6].to_string();
        if !existing.iter().any(|a| a.id == id) {
            return id;
        }
    }
}

/// Accepts "2026-12-15T21:30:00", "2026-12-15 21:30", or a bare "21:30" (next occurrence).
pub fn parse_time(s: &str, now: NaiveDateTime) -> Result<NaiveDateTime, ToolError> {
    let s = s.trim();
    for f in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Ok(t);
        }
    }
    // Accept offsets too ("...+05:30"); convert to local wall-clock.
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return Ok(t.with_timezone(&Local).naive_local());
    }
    // "7 AM" -> "7:00 AM" (chrono needs minutes).
    let with_minutes = match s.split_once(' ') {
        Some((h, ampm)) if h.chars().all(|c| c.is_ascii_digit()) => format!("{h}:00 {ampm}"),
        _ => s.to_string(),
    };
    for f in ["%H:%M", "%H:%M:%S", "%I:%M %p"] {
        if let Ok(t) = NaiveTime::parse_from_str(&with_minutes, f) {
            let today = now.date().and_time(t);
            return Ok(if today > now {
                today
            } else {
                today + Duration::days(1)
            });
        }
    }
    Err(ToolError::InvalidArgs(format!(
        "could not parse time '{s}'; use local ISO 8601 like 2026-12-15T21:30:00"
    )))
}

/// First time a new alarm rings: moves past times of repeating alarms forward,
/// and "weekdays" alarms off the weekend.
fn first_time(t: NaiveDateTime, repeat: Repeat, now: NaiveDateTime) -> NaiveDateTime {
    let weekend = matches!(t.weekday(), Weekday::Sat | Weekday::Sun);
    if t > now && !(repeat == Repeat::Weekdays && weekend) {
        return t;
    }
    let a = Alarm {
        id: String::new(),
        label: String::new(),
        kind: AlarmKind::Alarm,
        repeat,
        next: t,
        missed: false,
    };
    a.following(now).unwrap_or(t)
}

pub fn register(r: &mut ToolRegistry, store: Arc<AlarmStore>) {
    r.register(AlarmSet(store.clone()))
        .register(AlarmList(store.clone()))
        .register(AlarmCancel(store));
}

#[derive(Deserialize, JsonSchema)]
pub struct SetArgs {
    /// Local date-time, ISO 8601, e.g. "2026-12-15T21:30:00". Compute it from the current time for relative requests.
    pub time: String,
    /// What it is for, shown when it fires.
    pub label: String,
    /// "alarm" rings with sound; "reminder" is a quiet notification. Default alarm.
    pub kind: Option<AlarmKind>,
    /// Default once.
    pub repeat: Option<Repeat>,
}

pub struct AlarmSet(Arc<AlarmStore>);
#[async_trait]
impl TypedTool for AlarmSet {
    type Args = SetArgs;
    const NAME: &'static str = "alarm_set";
    const DESCRIPTION: &'static str =
        "Set an alarm or reminder at a local time, optionally repeating.";
    fn assess(&self, a: &SetArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let now = Local::now().naive_local();
        let t = first_time(parse_time(&a.time, now)?, a.repeat.unwrap_or_default(), now);
        if t <= now && a.repeat.unwrap_or_default() == Repeat::Once {
            return Err(ToolError::InvalidArgs(format!(
                "{t} is in the past (now is {})",
                now.format("%Y-%m-%d %H:%M")
            )));
        }
        let kind = a.kind.unwrap_or(AlarmKind::Alarm);
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!(
                "Set {kind:?} '{}' for {}",
                a.label,
                match a.repeat.unwrap_or_default() {
                    Repeat::Once => t.format("%a %d %b %H:%M").to_string(),
                    r => format!("{} ({r:?})", t.format("%a %d %b %H:%M")),
                }
            ),
        })
    }
    async fn run(&self, a: SetArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let now = Local::now().naive_local();
        let repeat = a.repeat.unwrap_or_default();
        let next = first_time(parse_time(&a.time, now)?, repeat, now);
        let saved = self.0.add(Alarm {
            id: String::new(),
            label: a.label,
            kind: a.kind.unwrap_or(AlarmKind::Alarm),
            repeat,
            next,
            missed: false,
        });
        Ok(
            json!({"id": saved.id, "fires_at": saved.next.format("%Y-%m-%d %H:%M:%S").to_string(), "repeat": saved.repeat, "kind": saved.kind}),
        )
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct AlarmList(Arc<AlarmStore>);
#[async_trait]
impl TypedTool for AlarmList {
    type Args = NoArgs;
    const NAME: &'static str = "alarm_list";
    const DESCRIPTION: &'static str = "List upcoming alarms and reminders.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List alarms".into(),
        })
    }
    async fn run(&self, _: NoArgs, _: &ToolContext) -> Result<Value, ToolError> {
        Ok(json!({"alarms": self.0.list()}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct CancelArgs {
    /// The alarm id from alarm_list.
    pub id: String,
}

pub struct AlarmCancel(Arc<AlarmStore>);
#[async_trait]
impl TypedTool for AlarmCancel {
    type Args = CancelArgs;
    const NAME: &'static str = "alarm_cancel";
    const DESCRIPTION: &'static str = "Cancel an alarm or reminder by id.";
    fn assess(&self, a: &CancelArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let found = self
            .0
            .list()
            .into_iter()
            .find(|x| x.id.eq_ignore_ascii_case(&a.id));
        let a =
            found.ok_or_else(|| ToolError::InvalidArgs(format!("no alarm with id {}", a.id)))?;
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Cancel '{}' ({})", a.label, a.next.format("%a %H:%M")),
        })
    }
    async fn run(&self, a: CancelArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let c = self
            .0
            .cancel(&a.id)
            .ok_or_else(|| ToolError::InvalidArgs(format!("no alarm with id {}", a.id)))?;
        Ok(json!({"cancelled": c.id, "label": c.label}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn parses_times() {
        let now = at(15, 20, 0);
        assert_eq!(
            parse_time("2026-12-15T21:30:00", now).unwrap(),
            at(15, 21, 30)
        );
        assert_eq!(parse_time("21:30", now).unwrap(), at(15, 21, 30));
        assert_eq!(parse_time("07:00", now).unwrap(), at(16, 7, 0));
        assert_eq!(parse_time("7 AM", now).unwrap(), at(16, 7, 0));
        assert!(parse_time("soon", now).is_err());
    }

    #[test]
    fn repeats() {
        // 2026-12-18 is a Friday.
        let a = Alarm {
            id: "x".into(),
            label: "l".into(),
            kind: AlarmKind::Alarm,
            repeat: Repeat::Weekdays,
            next: at(18, 7, 0),
            missed: false,
        };
        assert_eq!(a.following(at(18, 7, 0)), Some(at(21, 7, 0)));
        let d = Alarm {
            repeat: Repeat::Daily,
            ..a.clone()
        };
        assert_eq!(
            d.following(at(20, 12, 0)),
            Some(at(21, 7, 0)),
            "skips missed days"
        );
        assert_eq!(
            Alarm {
                repeat: Repeat::Once,
                ..a
            }
            .following(at(18, 8, 0)),
            None
        );
    }

    #[test]
    fn weekday_alarms_skip_the_weekend_from_the_start() {
        // Set on Friday evening for 07:00: Saturday is skipped.
        let (now, sat) = (at(18, 20, 0), at(19, 7, 0));
        assert_eq!(first_time(sat, Repeat::Weekdays, now), at(21, 7, 0));
        assert_eq!(first_time(sat, Repeat::Daily, now), sat);
        assert_eq!(first_time(at(18, 7, 0), Repeat::Daily, now), sat);
        assert_eq!(first_time(at(18, 7, 0), Repeat::Once, now), at(18, 7, 0));
    }

    #[test]
    fn store_fires_and_reschedules() {
        let dir = tempfile::tempdir().unwrap();
        let s = AlarmStore::open(dir.path().join("alarms.json"));
        s.add(Alarm {
            id: String::new(),
            label: "once".into(),
            kind: AlarmKind::Reminder,
            repeat: Repeat::Once,
            next: at(15, 21, 0),
            missed: false,
        });
        s.add(Alarm {
            id: String::new(),
            label: "daily".into(),
            kind: AlarmKind::Alarm,
            repeat: Repeat::Daily,
            next: at(15, 21, 0),
            missed: false,
        });
        assert!(s.take_due(at(15, 20, 59)).is_empty());
        let fired = s.take_due(at(15, 21, 0));
        assert_eq!(fired.len(), 2);
        assert!(!fired[0].missed);
        let left = s.list();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].next, at(16, 21, 0));
        // Survives a restart.
        let s2 = AlarmStore::open(dir.path().join("alarms.json"));
        assert_eq!(s2.list(), left);
        // Fired hours late -> marked missed.
        assert!(s2.take_due(at(17, 9, 0))[0].missed);
    }
}
