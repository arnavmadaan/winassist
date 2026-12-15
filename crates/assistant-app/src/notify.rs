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

#[cfg(windows)]
mod imp {
    use tauri_winrt_notification::{Duration, LoopableSound, Sound, Toast};
    pub fn show(title: &str, body: &str, loud: bool) {
        // Until WinAssist ships an installer that registers its own AppUserModelID,
        // toasts are attributed to PowerShell (documented limitation).
        let sound = if loud {
            Some(Sound::Loop(LoopableSound::Alarm))
        } else {
            Some(Sound::Default)
        };
        let r = Toast::new(Toast::POWERSHELL_APP_ID)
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
