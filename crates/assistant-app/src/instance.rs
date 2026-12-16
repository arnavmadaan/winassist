//! One WinAssist per user session. A second launch (Start menu, login,
//! double-click) asks the running one to show its window, then exits.
//!
//! Windows: a named mutex marks the running instance; a named auto-reset
//! event is the "show yourself" signal. Elsewhere this is a no-op.

/// What `acquire` decided.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Instance {
    /// We are the only instance. Keep this alive for the life of the process.
    Primary(Guard),
    /// Another instance is running and has been asked to show itself.
    AlreadyRunning,
}

#[cfg(windows)]
mod imp {
    use super::Instance;
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
        WaitForSingleObject,
    };
    use windows::core::w;

    pub struct Guard {
        mutex: HANDLE,
        event: HANDLE,
    }
    // The handles are process-wide kernel objects; using them from another
    // thread is fine.
    unsafe impl Send for Guard {}
    unsafe impl Sync for Guard {}

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.event);
                let _ = CloseHandle(self.mutex);
            }
        }
    }

    pub fn acquire() -> Instance {
        unsafe {
            let mutex = match CreateMutexW(None, true, w!("Local\\WinAssist.SingleInstance")) {
                Ok(h) => h,
                Err(e) => {
                    // Can't tell; run rather than refuse to start.
                    tracing::warn!("single-instance mutex: {e}");
                    return Instance::Primary(Guard {
                        mutex: HANDLE::default(),
                        event: HANDLE::default(),
                    });
                }
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(mutex);
                if let Ok(ev) = OpenEventW(EVENT_MODIFY_STATE, false, w!("Local\\WinAssist.Show")) {
                    let _ = SetEvent(ev);
                    let _ = CloseHandle(ev);
                }
                return Instance::AlreadyRunning;
            }
            let event =
                CreateEventW(None, false, false, w!("Local\\WinAssist.Show")).unwrap_or_default();
            Instance::Primary(Guard { mutex, event })
        }
    }

    impl Guard {
        /// Call `show` every time another launch asks us to come forward.
        pub fn on_show(&self, show: impl Fn() + Send + 'static) {
            if self.event.is_invalid() {
                return;
            }
            let ev = self.event.0 as usize;
            std::thread::Builder::new()
                .name("single-instance".into())
                .spawn(move || {
                    loop {
                        let r = unsafe { WaitForSingleObject(HANDLE(ev as _), INFINITE) };
                        if r.0 != 0 {
                            return; // handle closed or failed
                        }
                        show();
                    }
                })
                .ok();
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Instance;
    pub struct Guard;
    pub fn acquire() -> Instance {
        Instance::Primary(Guard)
    }
    impl Guard {
        pub fn on_show(&self, _show: impl Fn() + Send + 'static) {}
    }
}

pub use imp::{Guard, acquire};

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_sees_the_first_until_it_is_dropped() {
        let first = match acquire() {
            Instance::Primary(g) => g,
            Instance::AlreadyRunning => panic!("first acquire should be primary"),
        };
        assert!(matches!(acquire(), Instance::AlreadyRunning));
        drop(first);
        assert!(matches!(acquire(), Instance::Primary(_)));
    }
}
