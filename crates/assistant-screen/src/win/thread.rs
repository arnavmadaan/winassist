//! The dedicated UI Automation thread.
//!
//! UIA must never run on the UI thread (calls into our own windows deadlock,
//! calls into a hung app block). Every request is a closure sent to this
//! thread and answered through a oneshot channel, with a timeout. If a request
//! times out (the target app hangs), the thread is abandoned and a fresh one
//! started for the next request; refs from the old thread become stale.

use super::uia::UiaState;
use crate::refs::RefTable;
use assistant_core::screen::{ScreenError, ScreenResult};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Job = Box<dyn FnOnce(&mut UiaState) + Send>;

pub struct UiaThread {
    tx: Mutex<mpsc::Sender<Job>>,
    refs: Arc<Mutex<RefTable>>,
    own_pid: u32,
}

/// Windows sometimes answers the very first UI Automation call with an
/// unspecified error (seen on CI when two threads started it at once). Without
/// a retry that would switch screen reading off until the app is restarted.
fn start_uia(refs: Arc<Mutex<RefTable>>, own_pid: u32) -> Result<UiaState, String> {
    const ATTEMPTS: u32 = 5;
    let mut attempt = 1;
    loop {
        match UiaState::new(refs.clone(), own_pid) {
            Err(e) if attempt < ATTEMPTS => {
                tracing::warn!(attempt, "UI Automation did not start, trying again: {e}");
                std::thread::sleep(Duration::from_millis(100 * u64::from(attempt)));
                attempt += 1;
            }
            result => return result,
        }
    }
}

fn spawn(refs: Arc<Mutex<RefTable>>, own_pid: u32) -> Result<mpsc::Sender<Job>, String> {
    let (tx, rx) = mpsc::channel::<Job>();
    let (ready_tx, ready_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("winassist-uia".into())
        .spawn(move || {
            let mut st = match start_uia(refs, own_pid) {
                Ok(s) => {
                    let _ = ready_tx.send(Ok(()));
                    s
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            while let Ok(job) = rx.recv() {
                // Never let a panic kill the thread.
                if catch_unwind(AssertUnwindSafe(|| job(&mut st))).is_err() {
                    tracing::error!("panic on the UIA thread (request dropped)");
                }
            }
        })
        .map_err(|e| e.to_string())?;
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "UI Automation did not start in time".to_string())??;
    Ok(tx)
}

impl UiaThread {
    pub fn start(refs: Arc<Mutex<RefTable>>, own_pid: u32) -> Result<Self, String> {
        let tx = spawn(refs.clone(), own_pid)?;
        Ok(Self {
            tx: Mutex::new(tx),
            refs,
            own_pid,
        })
    }

    /// Run `f` on the UIA thread; fail with `Timeout` after `ms`.
    pub async fn call<T: Send + 'static>(
        &self,
        ms: u64,
        f: impl FnOnce(&mut UiaState) -> ScreenResult<T> + Send + 'static,
    ) -> ScreenResult<T> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let job: Job = Box::new(move |st| {
            let _ = tx.send(f(st));
        });
        if self.tx.lock().unwrap().send(job).is_err() {
            self.restart();
            return Err(ScreenError::Failed(
                "UI Automation thread stopped; try again".into(),
            ));
        }
        match tokio::time::timeout(Duration::from_millis(ms), rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(ScreenError::Failed("UI Automation request failed".into())),
            Err(_) => {
                tracing::warn!(ms, "UIA request timed out; restarting the UIA thread");
                self.restart();
                Err(ScreenError::Timeout(ms))
            }
        }
    }

    fn restart(&self) {
        match spawn(self.refs.clone(), self.own_pid) {
            Ok(tx) => *self.tx.lock().unwrap() = tx,
            Err(e) => tracing::error!("could not restart the UIA thread: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread() -> UiaThread {
        UiaThread::start(
            Arc::new(Mutex::new(RefTable::default())),
            std::process::id(),
        )
        .expect("UIA starts")
    }

    /// A hung request (a frozen target app) times out, and the next request
    /// runs on a fresh thread instead of queueing behind the hung one.
    #[tokio::test]
    async fn hung_request_times_out_and_thread_recovers() {
        let t = thread();
        let started = std::time::Instant::now();
        let r = t
            .call(300, |_| {
                std::thread::sleep(Duration::from_secs(5));
                Ok(())
            })
            .await;
        assert!(matches!(r, Err(ScreenError::Timeout(300))), "{r:?}");
        assert!(started.elapsed() < Duration::from_secs(2));
        let ok = t.call(2000, |_| Ok(42)).await;
        assert_eq!(ok.unwrap(), 42);
    }

    /// A panic inside a request is contained; the thread keeps serving.
    #[tokio::test]
    async fn panic_is_contained() {
        let t = thread();
        let r: ScreenResult<()> = t.call(2000, |_| panic!("boom")).await;
        assert!(r.is_err());
        assert_eq!(
            t.call(2000, |_| Ok("still here")).await.unwrap(),
            "still here"
        );
    }
}
