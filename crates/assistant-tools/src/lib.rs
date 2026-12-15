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

pub mod alarms;
pub mod files;
pub mod processes;
pub mod scheduler;
pub mod system;
pub mod winargs;

use assistant_core::ToolRegistry;
use std::sync::Arc;

/// Build the registry with every week-1 tool.
pub fn default_registry(alarms: Arc<alarms::AlarmStore>) -> ToolRegistry {
    let mut r = ToolRegistry::new();
    files::register(&mut r);
    processes::register(&mut r);
    alarms::register(&mut r, alarms);
    scheduler::register(&mut r);
    system::register(&mut r);
    r
}
