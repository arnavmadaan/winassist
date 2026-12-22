//! Making the local server reachable from the phone.
//!
//! * [`TunnelKind::Cloudflare`] (default): a Cloudflare *quick tunnel*
//!   (`cloudflared tunnel --url http://127.0.0.1:PORT`) gives a random
//!   `https://….trycloudflare.com` address with no account. Cloudflare only
//!   ever sees ciphertext (see `crypto`), but it does serve the phone app's
//!   HTML/JS over its TLS.
//! * [`crate::permanent`]: addresses that survive a restart (Tailscale Funnel or
//!   a Cloudflare named tunnel).
//! * [`TunnelKind::Lan`]: bind to the local network, `http://192.168.x.y:PORT`.
//!   For testing, or when the phone is on the same Wi-Fi.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TunnelKind {
    #[default]
    Cloudflare,
    Lan,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum TunnelState {
    #[default]
    Stopped,
    Starting(String),
    Online(String),
    Failed(String),
    /// Waiting for the user to do something, with a page to open if there is one.
    NeedsAction {
        text: String,
        url: Option<String>,
    },
}

impl TunnelState {
    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Online(u) => Some(u),
            _ => None,
        }
    }
}

/// Pinned cloudflared release. The hash is of the file served by Cloudflare's
/// GitHub release (downloaded over TLS on 2026-12-15); a mismatch aborts.
pub const CLOUDFLARED_VERSION: &str = "2026.12.0";
pub const CLOUDFLARED_SHA256: &str =
    "d0e5ea55d46d0d28e5b55029f5a960b08751594634eb75e43652aeeb0082bcba";
pub const CLOUDFLARED_URL: &str = "https://github.com/cloudflare/cloudflared/releases/download/2026.12.0/cloudflared-windows-amd64.exe";

/// Find the quick-tunnel URL in a line of cloudflared's log output.
pub fn parse_quick_tunnel_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '|' || c == '"')
        .unwrap_or(rest.len());
    let url = &rest[..end];
    let host = url.trim_start_matches("https://").trim_end_matches('/');
    let sub = host.strip_suffix(".trycloudflare.com")?;
    let ok = !sub.is_empty()
        && sub != "api"
        && sub
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    ok.then(|| format!("https://{host}"))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Locate cloudflared: a verified copy in `bin_dir`, else one on PATH (the
/// user installed it, e.g. with winget), else download the pinned release.
pub async fn ensure_cloudflared(bin_dir: &Path) -> anyhow::Result<PathBuf> {
    let exe = if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    };
    let local = bin_dir.join(exe);
    if let Ok(b) = tokio::fs::read(&local).await
        && sha256_hex(&b) == CLOUDFLARED_SHA256
    {
        return Ok(local);
    }
    if let Some(p) = which(exe) {
        return Ok(p);
    }
    if !cfg!(windows) {
        anyhow::bail!("install cloudflared and put it on PATH");
    }
    tracing::info!("downloading cloudflared {CLOUDFLARED_VERSION}");
    let bytes = reqwest::Client::builder()
        .user_agent("WinAssist")
        .build()?
        .get(CLOUDFLARED_URL)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let got = sha256_hex(&bytes);
    if got != CLOUDFLARED_SHA256 {
        anyhow::bail!("cloudflared download has the wrong SHA-256 ({got}); not using it");
    }
    tokio::fs::create_dir_all(bin_dir).await?;
    let tmp = bin_dir.join("cloudflared.download");
    tokio::fs::write(&tmp, &bytes).await?;
    tokio::fs::rename(&tmp, &local).await?;
    Ok(local)
}

pub(crate) fn which(exe: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(exe))
            .find(|f| f.is_file())
    })
}

/// A running tunnel. Dropping it stops cloudflared.
pub struct Tunnel {
    pub state: watch::Receiver<TunnelState>,
    _task: Option<tokio::task::JoinHandle<()>>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        if let Some(t) = &self._task {
            t.abort();
        }
    }
}

impl Tunnel {
    pub(crate) fn running(
        state: watch::Receiver<TunnelState>,
        task: tokio::task::JoinHandle<()>,
    ) -> Self {
        Self {
            state,
            _task: Some(task),
        }
    }

    /// A state that won't change until the settings do.
    pub(crate) fn fixed(state: TunnelState) -> Self {
        Self {
            state: watch::channel(state).1,
            _task: None,
        }
    }

    pub fn lan(port: u16) -> Self {
        let url = match lan_ip() {
            Some(ip) => TunnelState::Online(format!("http://{ip}:{port}")),
            None => TunnelState::Failed("no local network address found".into()),
        };
        Self::fixed(url)
    }

    /// Start (and keep restarting) a Cloudflare quick tunnel to `port`.
    pub fn cloudflare(bin_dir: PathBuf, port: u16) -> Self {
        let (tx, rx) = watch::channel(TunnelState::Starting("preparing cloudflared".into()));
        let task = tokio::spawn(async move {
            let mut backoff = 2u64;
            loop {
                let bin = match ensure_cloudflared(&bin_dir).await {
                    Ok(b) => b,
                    Err(e) => {
                        tracing::warn!("could not get cloudflared: {e:#}");
                        let _ = tx.send(TunnelState::Failed(format!("cloudflared: {e}")));
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        continue;
                    }
                };
                let _ = tx.send(TunnelState::Starting("connecting to Cloudflare".into()));
                match run_cloudflared(&bin, port, &tx).await {
                    Ok(()) => {}
                    Err(e) => {
                        tracing::warn!("tunnel stopped: {e:#}");
                        let _ = tx.send(TunnelState::Failed(e.to_string()));
                    }
                }
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(60);
            }
        });
        Self::running(rx, task)
    }
}

async fn run_cloudflared(
    bin: &Path,
    port: u16,
    tx: &watch::Sender<TunnelState>,
) -> anyhow::Result<()> {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args([
        "tunnel",
        "--no-autoupdate",
        "--url",
        &format!("http://127.0.0.1:{port}"),
    ])
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .stdin(Stdio::null())
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn()?;
    crate::job::tie_to_this_process(&child);
    let stderr = child.stderr.take().expect("piped");
    let mut lines = BufReader::new(stderr).lines();
    let mut last = String::new();
    let mut ready: Option<tokio::task::JoinHandle<()>> = None;
    while let Some(line) = lines.next_line().await? {
        if let Some(url) = parse_quick_tunnel_url(&line) {
            tracing::info!("tunnel address assigned; waiting for it to go live");
            // cloudflared prints the address before Cloudflare's DNS has it.
            // A phone that looks it up too early gets "name not resolved"
            // (and may cache that), so only announce it once it works.
            let _ = tx.send(TunnelState::Starting(
                "waiting for the new address to go live".into(),
            ));
            if let Some(h) = ready.take() {
                h.abort();
            }
            ready = Some(tokio::spawn(announce_when_live(
                tx.clone(),
                url.clone(),
                move || {
                    let url = url.clone();
                    async move { wait_until_live(&url, Duration::from_secs(60)).await }
                },
            )));
        } else if line.contains("ERR") {
            last = line.clone();
        }
    }
    if let Some(h) = ready {
        h.abort();
    }
    let status = child.wait().await?;
    anyhow::bail!("cloudflared exited ({status}): {last}")
}

/// Show the address once `check` (one round of waiting) says it works, however
/// long that takes: Cloudflare usually publishes a quick tunnel's address in
/// seconds but at times needs 5 to 20 minutes, and a QR code for an address
/// that doesn't exist yet only gives the phone an error.
async fn announce_when_live<F, Fut>(tx: watch::Sender<TunnelState>, url: String, check: F)
where
    F: Fn() -> Fut,
    Fut: Future<Output = bool>,
{
    let started = tokio::time::Instant::now();
    while !check().await {
        let minutes = started.elapsed().as_secs() / 60;
        let _ = tx.send(TunnelState::Starting(format!(
            "Cloudflare is slow to publish the new address ({minutes} min so far, it can take 20). \
             The QR code works as soon as it is there. On the same Wi-Fi, \"Same Wi-Fi only\" works right away"
        )));
    }
    tracing::info!(
        seconds = started.elapsed().as_secs(),
        "phone address is ready"
    );
    let _ = tx.send(TunnelState::Online(url));
}

/// Wait (up to `limit`) until an address resolves and serves the phone app;
/// says whether it did. DNS is checked over HTTPS at Cloudflare first, so
/// this PC's resolver never caches a "no such name" answer for it.
pub(crate) async fn wait_until_live(url: &str, limit: Duration) -> bool {
    let Some(host) = url.strip_prefix("https://") else {
        return false;
    };
    let host = host.split(':').next().unwrap_or(host);
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
    else {
        return false;
    };
    let deadline = tokio::time::Instant::now() + limit;
    let mut resolved = false;
    while tokio::time::Instant::now() < deadline {
        if !resolved {
            resolved = doh_has_answer(&client, host).await;
        }
        if resolved && serves_winassist(&client, url).await {
            tracing::info!("tunnel address is live");
            return true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    tracing::warn!(in_dns = resolved, "tunnel address did not answer in time");
    false
}

/// Does `url` lead to a WinAssist phone app (and not, say, a parked page)?
async fn serves_winassist(client: &reqwest::Client, url: &str) -> bool {
    let Ok(r) = client
        .get(format!("{url}/manifest.webmanifest"))
        .send()
        .await
    else {
        return false;
    };
    r.status().is_success()
        && r.json::<serde_json::Value>()
            .await
            .is_ok_and(|v| v["name"] == "WinAssist")
}

async fn doh_has_answer(client: &reqwest::Client, host: &str) -> bool {
    let Ok(r) = client
        // `host` was validated by the caller (a-z, 0-9, '-', '.').
        .get(format!(
            "https://cloudflare-dns.com/dns-query?name={host}&type=A"
        ))
        .header("accept", "application/dns-json")
        .send()
        .await
    else {
        // DNS-over-HTTPS blocked: fall back to probing the address directly.
        return true;
    };
    match r.json::<serde_json::Value>().await {
        Ok(v) => v["Status"] == 0 && v["Answer"].as_array().is_some_and(|a| !a.is_empty()),
        Err(_) => true,
    }
}

/// The address other devices on the LAN would use for this PC (no packets are sent).
pub fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?; // TEST-NET-1, never routed
    s.local_addr()
        .ok()
        .map(|a| a.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_quick_tunnel_url() {
        let line = "2026-12-15T22:05:40Z INF |  https://brave-otter-quiet-lake.trycloudflare.com                                     |";
        assert_eq!(
            parse_quick_tunnel_url(line).as_deref(),
            Some("https://brave-otter-quiet-lake.trycloudflare.com")
        );
        assert_eq!(
            parse_quick_tunnel_url("INF Requesting new quick Tunnel on trycloudflare.com..."),
            None
        );
        assert_eq!(
            parse_quick_tunnel_url("Post \"https://api.trycloudflare.com/tunnel\": dial tcp"),
            None
        );
        assert_eq!(
            parse_quick_tunnel_url("see https://evil.example.com/x.trycloudflare.com"),
            None
        );
        assert_eq!(
            parse_quick_tunnel_url("https://UPPER.trycloudflare.com"),
            None
        );
    }
    /// A slow address is never shown early, and the wait is explained.
    #[tokio::test]
    async fn slow_address_is_announced_only_when_live() {
        let (tx, mut rx) = watch::channel(TunnelState::default());
        let live = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
        let checks = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let (l, c) = (live.clone(), checks.clone());
        let task = tokio::spawn(announce_when_live(
            tx,
            "https://a.example".into(),
            move || {
                let (l, c) = (l.clone(), c.clone());
                async move {
                    // Two rounds fail, the third waits for the test.
                    if c.fetch_add(1, std::sync::atomic::Ordering::SeqCst) < 2 {
                        return false;
                    }
                    l.acquire().await.is_ok()
                }
            },
        ));
        let s = rx
            .wait_for(|s| matches!(s, TunnelState::Starting(_)))
            .await
            .unwrap()
            .clone();
        assert!(matches!(&s, TunnelState::Starting(m) if m.contains("Same Wi-Fi only")));
        while checks.load(std::sync::atomic::Ordering::SeqCst) < 3 {
            tokio::task::yield_now().await;
        }
        assert!(!matches!(*rx.borrow(), TunnelState::Online(_)));
        live.add_permits(1);
        task.await.unwrap();
        assert!(matches!(&*rx.borrow(), TunnelState::Online(u) if u == "https://a.example"));
    }
    #[test]
    fn hashing() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
