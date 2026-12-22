//! Make tunnel helpers (cloudflared, tailscale) end when WinAssist ends, even
//! if WinAssist is killed or crashes. Without this a leftover helper would
//! keep the public address open, and block it for the next start.

#[cfg(windows)]
pub fn tie_to_this_process(child: &tokio::process::Child) {
    use std::sync::OnceLock;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    // The handle is never closed by us; Windows closes it when we exit, which
    // ends every process in the job.
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size_of_val(&info) as u32,
        )
        .ok()?;
        Some(job.0 as usize)
    });
    if let (Some(job), Some(h)) = (job, child.raw_handle()) {
        let r = unsafe { AssignProcessToJobObject(HANDLE(*job as _), HANDLE(h as _)) };
        if r.is_err() {
            tracing::warn!("could not tie the tunnel helper to WinAssist");
        }
    }
}

#[cfg(not(windows))]
pub fn tie_to_this_process(_child: &tokio::process::Child) {}

#[cfg(all(test, windows))]
mod tests {
    /// Assigning works and leaves the helper running while we are alive.
    #[tokio::test]
    async fn helper_joins_the_job() {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::IsProcessInJob;
        let mut c = tokio::process::Command::new("ping")
            .args(["-n", "20", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        super::tie_to_this_process(&c);
        let mut inside = windows::core::BOOL(0);
        unsafe { IsProcessInJob(HANDLE(c.raw_handle().unwrap() as _), None, &mut inside).unwrap() };
        assert!(inside.as_bool());
        assert!(c.try_wait().unwrap().is_none());
    }
}
