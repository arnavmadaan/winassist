//! Desktop notifications (Windows toast).

use assistant_tools::alarms::{Alarm, AlarmKind};

pub fn alarm(a: &Alarm) {
    let title = match (a.kind, a.missed) {
        (_, true) => "Missed while WinAssist was closed",
        (AlarmKind::Alarm, _) => "Alarm",
        (AlarmKind::Reminder, _) => "Reminder",
    };
    imp::show(title, &a.label, a.kind == AlarmKind::Alarm && !a.missed);
}

pub fn info(title: &str, body: &str) {
    imp::show(title, body, false);
}

#[cfg(windows)]
mod imp {
    use tauri_winrt_notification::{Duration, LoopableSound, Sound, Toast};
    /// Must match `AppUserModelID` in installer/winassist.iss.
    const INSTALLED_APP_ID: &str = "WinAssist.WinAssist";

    fn app_id() -> &'static str {
        let installed = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|d| d.join("unins000.exe")))
            .is_some_and(|u| u.exists());
        if installed {
            INSTALLED_APP_ID
        } else {
            Toast::POWERSHELL_APP_ID
        }
    }

    pub fn show(title: &str, body: &str, loud: bool) {
        // Installed copies have a Start menu shortcut carrying WinAssist's own
        // AppUserModelID; portable copies fall back to PowerShell's.
        let sound = if loud {
            Some(Sound::Loop(LoopableSound::Alarm))
        } else {
            Some(Sound::Default)
        };
        let r = Toast::new(app_id())
            .title(title)
            .text1(body)
            .sound(sound)
            .duration(if loud {
                Duration::Long
            } else {
                Duration::Short
            })
            .show();
        if let Err(e) = r {
            tracing::warn!("toast failed: {e}");
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn show(title: &str, body: &str, _loud: bool) {
        tracing::info!("notification: {title}: {body}");
    }
}
