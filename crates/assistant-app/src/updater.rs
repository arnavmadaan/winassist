//! Keeps WinAssist up to date: looks for a signed release, downloads it in
//! the background, and installs it when the user clicks. Checking and
//! verification live in the `assistant-update` crate.

use assistant_update::{Check, Feed, Manifest, clean_up, matches};
use semver::Version;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// This build's version. The update test builds two versions of the same code.
pub const VERSION: &str = match option_env!("WINASSIST_BUILD_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// Fixed at build time, so nothing on the PC can point the app elsewhere.
const FEED: &str = match option_env!("WINASSIST_UPDATE_FEED") {
    Some(v) => v,
    None => "https://github.com/arnavmadaan/winassist/releases/latest/download/latest.json",
};
const PUBLIC_KEY: &str = match option_env!("WINASSIST_UPDATE_PUBKEY") {
    Some(v) => v,
    None => include_str!("../../assistant-update/update-key.pub"),
};

const FIRST_CHECK: Duration = Duration::from_secs(10);
const EVERY: Duration = Duration::from_secs(12 * 3600);
const AFTER_ERROR: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// This build has no update key yet.
    Off,
    Idle,
    Checking,
    UpToDate,
    NothingPublished,
    Downloading(Version),
    Ready(Box<Manifest>, PathBuf),
    /// Newer version found, but this copy wasn't installed with the installer.
    Portable(Version),
    Failed(String),
}

pub struct Updater {
    feed: Option<Feed>,
    dir: PathBuf,
    current: Version,
    state: Mutex<State>,
    automatic: AtomicBool,
    check_now: tokio::sync::Notify,
    /// Called whenever the state changes (repaints the window).
    changed: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// The installer leaves its uninstaller next to the exe.
fn is_installed() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("unins000.exe")))
        .is_some_and(|u| u.is_file())
}

impl Updater {
    pub fn new(data_dir: &std::path::Path, automatic: bool) -> Arc<Self> {
        let feed = if PUBLIC_KEY.trim().is_empty() {
            None
        } else {
            Feed::new(FEED, PUBLIC_KEY)
                .map_err(|e| tracing::error!("update feed: {e}"))
                .ok()
        };
        Arc::new(Self {
            state: Mutex::new(if feed.is_some() {
                State::Idle
            } else {
                State::Off
            }),
            feed,
            dir: data_dir.join("updates"),
            current: Version::parse(VERSION).unwrap_or(Version::new(0, 0, 0)),
            automatic: AtomicBool::new(automatic),
            check_now: tokio::sync::Notify::new(),
            changed: Mutex::new(None),
        })
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    pub fn set_automatic(&self, on: bool) {
        self.automatic.store(on, Ordering::SeqCst);
    }
    pub fn check_now(&self) {
        self.check_now.notify_one();
    }
    pub fn on_change(&self, f: impl Fn() + Send + 'static) {
        *self.changed.lock().unwrap() = Some(Box::new(f));
    }

    fn set(&self, s: State) {
        tracing::info!("updates: {s:?}");
        *self.state.lock().unwrap() = s;
        if let Some(f) = self.changed.lock().unwrap().as_ref() {
            f();
        }
    }

    /// Runs for the life of the app.
    pub async fn run(self: Arc<Self>) {
        let Some(feed) = self.feed.clone() else {
            return;
        };
        clean_up(&self.dir, &self.current);
        let mut wait = FIRST_CHECK;
        loop {
            let asked = tokio::select! {
                _ = tokio::time::sleep(wait) => false,
                _ = self.check_now.notified() => true,
            };
            wait = EVERY;
            // Again, because right after an update the installer that started
            // this app may still have been running, and Windows keeps its file.
            clean_up(&self.dir, &self.current);
            if !asked && !self.automatic.load(Ordering::SeqCst) {
                continue;
            }
            let before = self.state();
            if let Err(e) = self.update(&feed).await {
                tracing::warn!("update check failed: {e:#}");
                wait = AFTER_ERROR;
                // Being offline now doesn't undo a finished download.
                self.set(if matches!(before, State::Ready(..)) {
                    before
                } else {
                    State::Failed(format!("{e}"))
                });
            }
        }
    }

    async fn update(&self, feed: &Feed) -> anyhow::Result<()> {
        let already = match self.state() {
            State::Ready(m, _) => Some(m.version),
            _ => {
                self.set(State::Checking);
                None
            }
        };
        let m = match feed.check(&self.current).await? {
            Check::UpToDate => {
                self.set(State::UpToDate);
                return Ok(());
            }
            Check::NothingPublished => {
                self.set(State::NothingPublished);
                return Ok(());
            }
            Check::Available(m) => m,
        };
        if already.as_ref() == Some(&m.version) {
            return Ok(());
        }
        if !is_installed() {
            self.set(State::Portable(m.version));
            return Ok(());
        }
        self.set(State::Downloading(m.version.clone()));
        let path = feed.download(&m, &self.dir).await?;
        crate::notify::info(
            &format!("WinAssist {} is ready", m.version),
            "Open WinAssist and click Restart to update.",
        );
        self.set(State::Ready(Box::new(m), path));
        Ok(())
    }

    /// Start the downloaded installer. The caller quits the app right after;
    /// the installer waits for that, replaces the files and starts it again.
    pub fn install(&self) -> Result<(), String> {
        let State::Ready(m, path) = self.state() else {
            return Err("No update is ready.".into());
        };
        // Checked again because time has passed since the download.
        if !matches(&path, &m) {
            let _ = std::fs::remove_file(&path);
            self.set(State::Idle);
            self.check_now();
            return Err("The downloaded update was changed on disk. Downloading it again.".into());
        }
        // The installer remembers its first-run choices; the setting in the
        // app is newer.
        let login = if crate::autostart::is_enabled() {
            "startatlogin"
        } else {
            "!startatlogin"
        };
        std::process::Command::new(&path)
            .args([
                "/SILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/RELAUNCH=1",
                &format!("/MERGETASKS={login}"),
            ])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Could not start the update: {e}"))
    }
}
