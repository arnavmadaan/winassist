//! Desktop notifications (Windows toast) and the alarm sound.

use assistant_tools::alarms::{Alarm, AlarmKind};

/// Whether this one should ring until it is dismissed.
pub fn is_loud(a: &Alarm) -> bool {
    a.kind == AlarmKind::Alarm && !a.missed
}

/// Start ringing. A toast alone rings for about 25 seconds, and not at all when
/// Do Not Disturb hides it, so WinAssist plays the sound itself.
/// Returns false if there is no sound to play.
pub fn start_ringing() -> bool {
    imp::start_ringing()
}

pub fn stop_ringing() {
    imp::stop_ringing()
}

/// Show the toast. `ringing`: the sound is already playing, so keep it silent.
pub fn alarm(a: &Alarm, ringing: bool) {
    let title = match (a.kind, a.missed) {
        (_, true) => "Missed while WinAssist was closed",
        (AlarmKind::Alarm, _) => "Alarm",
        (AlarmKind::Reminder, _) => "Reminder",
    };
    imp::show(title, &a.label, is_loud(a), ringing);
}

pub fn info(title: &str, body: &str) {
    imp::show(title, body, false, false);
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

    pub fn start_ringing() -> bool {
        use windows::Win32::Media::Audio::{
            PlaySoundW, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_NODEFAULT,
        };
        let dir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let wav = windows::core::HSTRING::from(format!(r"{dir}\Media\Alarm01.wav"));
        unsafe {
            PlaySoundW(
                &wav,
                None,
                SND_FILENAME | SND_ASYNC | SND_LOOP | SND_NODEFAULT,
            )
        }
        .as_bool()
    }

    pub fn stop_ringing() {
        use windows::Win32::Media::Audio::{PlaySoundW, SND_FLAGS};
        let _ = unsafe { PlaySoundW(windows::core::PCWSTR::null(), None, SND_FLAGS(0)) };
    }

    pub fn show(title: &str, body: &str, loud: bool, ringing: bool) {
        // Installed copies have a Start menu shortcut carrying WinAssist's own
        // AppUserModelID; portable copies fall back to PowerShell's.
        let sound = if ringing {
            None
        } else if loud {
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
    pub fn start_ringing() -> bool {
        false
    }
    pub fn stop_ringing() {}
    pub fn show(title: &str, body: &str, _loud: bool, _ringing: bool) {
        tracing::info!("notification: {title}: {body}");
    }
}
