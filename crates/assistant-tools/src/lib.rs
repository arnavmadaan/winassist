//! # assistant-tools
//!
//! The tools WinAssist exposes to the model. Each module registers a group:
//!
//! | module | tools |
//! |---|---|
//! | [`files`] | `files_list`, `files_read`, `files_write`, `files_create_folder`, `files_move`, `files_delete`, `files_search` |
//! | [`processes`] | `process_list`, `app_open`, `process_kill` |
//! | [`alarms`] | `alarm_set`, `alarm_list`, `alarm_cancel` |
//! | [`scheduler`] | `schedule_create`, `schedule_list`, `schedule_delete`, `schedule_run_now` |
//! | [`system`] | `system_info` |
//! | [`personalize`] | `personalization_get`, `wallpaper_set`, `theme_set`, `accent_color_set`, `taskbar_set` |
//! | [`audio`] | `volume_get`, `volume_set` |
//! | [`display`] | `brightness_get`, `brightness_set` |
//! | [`wifi`] | `wifi_list`, `wifi_connect`, `wifi_disconnect` |
//! | [`bluetooth`] | `bluetooth_list`, `bluetooth_connect`, `bluetooth_disconnect`, `bluetooth_pair`, `bluetooth_unpair` |
//! | [`radios`] | `radio_set`, `settings_open` |

pub mod alarms;
pub mod audio;
pub mod bluetooth;
pub mod display;
pub mod files;
pub mod personalize;
pub mod processes;
pub mod radios;
pub mod scheduler;
pub mod system;
pub mod wifi;
pub mod winargs;
#[cfg(windows)]
pub mod winutil;

use assistant_core::ToolRegistry;
use std::sync::Arc;

/// Build the registry with every tool.
pub fn default_registry(alarms: Arc<alarms::AlarmStore>) -> ToolRegistry {
    let mut r = ToolRegistry::new();
    files::register(&mut r);
    processes::register(&mut r);
    alarms::register(&mut r, alarms);
    scheduler::register(&mut r);
    system::register(&mut r);
    personalize::register(&mut r);
    audio::register(&mut r);
    display::register(&mut r);
    wifi::register(&mut r);
    bluetooth::register(&mut r);
    radios::register(&mut r);
    r
}
