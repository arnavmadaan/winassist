//! Keep the PC and its display awake while a phone is watching or a phone task
//! is running, so the screen doesn't go dark or lock half-way.

use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};

/// The request belongs to a thread, so a small one holds it until this guard
/// is dropped.
pub struct KeepAwake(#[allow(dead_code)] std::sync::mpsc::Sender<()>);

impl KeepAwake {
    pub fn start() -> Self {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
            };
            let _ = rx.recv(); // returns when the guard is dropped
            unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
        });
        Self(tx)
    }
}
