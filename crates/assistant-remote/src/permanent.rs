//! Phone addresses that stay the same after a restart.
//!
//! * **Tailscale Funnel** (free, no domain needed): `tailscale funnel` serves
//!   the local port at `https://<pc>.<tailnet>.ts.net`. The phone needs no app.
//! * **Cloudflare named tunnel** (needs a domain on Cloudflare): `cloudflared
//!   tunnel run` with the tunnel's token; the user points a hostname at
//!   `http://localhost:<port>` once in the Cloudflare dashboard.
//!
//! Browsers keep the phone's key per address, so with either of these a phone
//! stays paired until it is removed.

use crate::tunnel::{Tunnel, TunnelState, ensure_cloudflared, wait_until_live};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;

pub const TAILSCALE_DOWNLOAD: &str = "https://tailscale.com/download/windows";
pub const CLOUDFLARE_DASHBOARD: &str = "https://dash.cloudflare.com/";
/// The only ports Tailscale Funnel accepts, best first.
const FUNNEL_PORTS: [u16; 3] = [443, 8443, 10000];
/// Tailscale says a first Funnel address can take 10 minutes to reach DNS.
const FIRST_ADDRESS_WAIT: Duration = Duration::from_secs(10 * 60);
const RETRY: Duration = Duration::from_secs(10);

type Tx = watch::Sender<TunnelState>;

/// Send only real changes, so the UI isn't woken for nothing.
fn set(tx: &Tx, s: TunnelState) {
    tx.send_if_modified(|cur| {
        let changed = *cur != s;
        *cur = s;
        changed
    });
}

fn action(text: impl Into<String>, url: Option<String>) -> TunnelState {
    TunnelState::NeedsAction {
        text: text.into(),
        url,
    }
}

fn command(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

/// Aborts a helper task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// ------------------------------------------------------------ Tailscale

pub fn find_tailscale() -> Option<PathBuf> {
    if cfg!(windows) {
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
        if let Some(p) = pf.map(|d| d.join("Tailscale").join("tailscale.exe"))
            && p.is_file()
        {
            return Some(p);
        }
        return crate::tunnel::which("tailscale.exe");
    }
    crate::tunnel::which("tailscale")
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TsStatus {
    backend_state: String,
    #[serde(default, rename = "AuthURL")]
    auth_url: String,
}

/// What `tailscale status --json` says the user must do, if anything.
fn tailscale_todo(json: &[u8]) -> Result<Option<TunnelState>, String> {
    let s: TsStatus = serde_json::from_slice(json)
        .map_err(|e| format!("could not read Tailscale status: {e}"))?;
    Ok(match s.backend_state.as_str() {
        "Running" => None,
        "NeedsLogin" => Some(action(
            "Sign in to Tailscale (from its icon near the clock).",
            tailscale_login_url(&s.auth_url),
        )),
        "NeedsMachineAuth" => Some(action(
            "Approve this PC in your Tailscale admin page.",
            Some("https://login.tailscale.com/admin/machines".into()),
        )),
        "Stopped" => Some(action(
            "Tailscale is switched off. Connect it from its icon near the clock.",
            None,
        )),
        _ => Some(TunnelState::Starting("waiting for Tailscale".into())),
    })
}

/// A sign-in or approval link printed by the CLI. Only Tailscale's own login
/// host is accepted, because the UI opens this in the browser.
fn tailscale_login_url(line: &str) -> Option<String> {
    let at = line.find("https://login.tailscale.com/")?;
    let url = line[at..].split_whitespace().next()?;
    Some(url.to_string())
}

/// The public address in a line of `tailscale funnel` output.
fn parse_funnel_url(line: &str) -> Option<String> {
    let url = line.trim().trim_end_matches('/');
    let host = url.strip_prefix("https://")?;
    let (name, port) = match host.split_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (host, None),
    };
    let ok = name.ends_with(".ts.net")
        && valid_hostname(name)
        && port.is_none_or(|p| p.parse::<u16>().is_ok());
    ok.then(|| url.to_string())
}

enum FunnelEnd {
    PortTaken,
    Exited(String),
}

async fn run_funnel(bin: &Path, public: u16, local: u16, tx: &Tx) -> anyhow::Result<FunnelEnd> {
    // Foreground mode: Tailscale removes the address again when this process
    // ends, so nothing stays exposed after WinAssist quits, and the user's
    // own `tailscale serve`/`funnel` settings are never touched.
    let mut child = command(bin)
        .arg("funnel")
        .arg(format!("--https={public}"))
        .arg(format!("http://127.0.0.1:{local}"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    crate::job::tie_to_this_process(&child);
    let mut lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let err = read_all(&mut child);
    let mut live: Option<AbortOnDrop> = None;
    let mut last = String::new();
    // "Available within your tailnet" would mean it isn't public.
    let mut public_seen = false;
    while let Some(line) = lines.next_line().await? {
        if line.starts_with("Available on the internet") {
            public_seen = true;
        } else if let Some(url) = tailscale_login_url(&line) {
            set(
                tx,
                action(
                    "One click left: allow Tailscale Funnel for your account.",
                    Some(url),
                ),
            );
        } else if public_seen
            && live.is_none()
            && let Some(url) = parse_funnel_url(&line)
        {
            set(
                tx,
                TunnelState::Starting(
                    "waiting for the address to go live (up to 10 minutes the first time)".into(),
                ),
            );
            let tx = tx.clone();
            live = Some(AbortOnDrop(tokio::spawn(async move {
                wait_until_live(&url, FIRST_ADDRESS_WAIT).await;
                set(&tx, TunnelState::Online(url));
            })));
        } else if !line.trim().is_empty() {
            last = line;
        }
    }
    drop(live);
    let _ = child.wait().await;
    let err = err.await.unwrap_or_default();
    if err.contains("already") {
        return Ok(FunnelEnd::PortTaken);
    }
    let msg = err
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(str::to_string)
        .unwrap_or(last);
    Ok(FunnelEnd::Exited(msg))
}

/// Collect stderr (first 8 KB) while stdout is being read.
fn read_all(child: &mut Child) -> tokio::task::JoinHandle<String> {
    let e = child.stderr.take();
    tokio::spawn(async move {
        let mut s = Vec::new();
        if let Some(e) = e {
            let mut e = BufReader::new(e);
            let _ = (&mut e).take(8192).read_to_end(&mut s).await;
            let _ = tokio::io::copy(&mut e, &mut tokio::io::sink()).await;
        }
        String::from_utf8_lossy(&s).into_owned()
    })
}

async fn tailscale_loop(find: impl Fn() -> Option<PathBuf>, local: u16, tx: Tx, retry: Duration) {
    let mut port = 0;
    loop {
        let Some(bin) = find() else {
            set(
                &tx,
                action(
                    "Install Tailscale (free) and sign in. WinAssist does the rest.",
                    Some(TAILSCALE_DOWNLOAD.into()),
                ),
            );
            tokio::time::sleep(retry).await;
            continue;
        };
        let status = command(&bin)
            .args(["status", "--json", "--peers=false"])
            .output()
            .await;
        let todo = match status {
            Ok(o) if !o.stdout.is_empty() => {
                tailscale_todo(&o.stdout).unwrap_or_else(|e| Some(TunnelState::Failed(e)))
            }
            Ok(o) => Some(TunnelState::Failed(format!(
                "Tailscale isn't answering: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            ))),
            Err(e) => Some(TunnelState::Failed(format!("Tailscale: {e}"))),
        };
        if let Some(s) = todo {
            set(&tx, s);
            tokio::time::sleep(retry).await;
            continue;
        }
        set(&tx, TunnelState::Starting("asking Tailscale".into()));
        match run_funnel(&bin, FUNNEL_PORTS[port], local, &tx).await {
            Ok(FunnelEnd::PortTaken) if port + 1 < FUNNEL_PORTS.len() => {
                port += 1;
                continue;
            }
            Ok(FunnelEnd::PortTaken) => {
                port = 0;
                set(
                    &tx,
                    TunnelState::Failed(
                        "Tailscale is already sharing something else on ports 443, 8443 and 10000"
                            .into(),
                    ),
                );
            }
            // While the user is approving Funnel, keep showing the link.
            Ok(FunnelEnd::Exited(_)) if matches!(*tx.borrow(), TunnelState::NeedsAction { .. }) => {
            }
            Ok(FunnelEnd::Exited(m)) => {
                set(&tx, TunnelState::Failed(format!("Tailscale stopped: {m}")))
            }
            Err(e) => set(&tx, TunnelState::Failed(format!("Tailscale: {e}"))),
        }
        tokio::time::sleep(retry).await;
    }
}

// ------------------------------------------------------------ Cloudflare

fn valid_hostname(h: &str) -> bool {
    h.len() <= 253
        && h.contains('.')
        && h.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

/// Accept "pc.example.com" or a pasted "https://pc.example.com/".
pub fn clean_hostname(s: &str) -> Result<String, String> {
    let h = s.trim().to_ascii_lowercase();
    let h = h
        .strip_prefix("https://")
        .unwrap_or(&h)
        .trim_end_matches('/');
    if valid_hostname(h) {
        Ok(h.to_string())
    } else {
        Err("Enter the address from Cloudflare, like pc.example.com.".into())
    }
}

/// Pull the tunnel token out of whatever was pasted: the token itself or the
/// whole `cloudflared … service install eyJ…` command from the dashboard.
pub fn clean_token(s: &str) -> Result<String, String> {
    use base64::Engine;
    #[derive(Deserialize)]
    struct Parts {
        #[serde(rename = "a")]
        _account: String,
        #[serde(rename = "t")]
        _tunnel: String,
        #[serde(rename = "s")]
        _secret: String,
    }
    s.split_whitespace()
        .rev()
        .map(|w| w.trim_matches(['"', '\'']))
        .find(|w| {
            base64::engine::general_purpose::STANDARD
                .decode(w)
                .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(w))
                .is_ok_and(|b| serde_json::from_slice::<Parts>(&b).is_ok())
        })
        .map(str::to_string)
        .ok_or_else(|| "That isn't a Cloudflare tunnel token. Copy the whole command that Cloudflare shows after creating the tunnel.".into())
}

async fn run_named(
    bin: &Path,
    token: &str,
    url: &str,
    port: u16,
    first_wait: Duration,
    tx: &Tx,
) -> anyhow::Result<()> {
    let mut child = command(bin)
        .args(["tunnel", "--no-autoupdate", "run"])
        // Not on the command line, where other programs could read it.
        .env("TUNNEL_TOKEN", token)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    crate::job::tie_to_this_process(&child);
    let mut lines = BufReader::new(child.stderr.take().expect("piped")).lines();
    let mut last = String::new();
    let mut live: Option<AbortOnDrop> = None;
    while let Some(line) = lines.next_line().await? {
        if line.contains("Registered tunnel connection") && live.is_none() {
            set(
                tx,
                TunnelState::Starting("connected; checking the address".into()),
            );
            let (tx, url) = (tx.clone(), url.to_string());
            live = Some(AbortOnDrop(tokio::spawn(async move {
                // Unlike a quick tunnel, the address only works once the user
                // has pointed it here, so say exactly what is missing.
                while !wait_until_live(&url, first_wait).await {
                    set(
                        &tx,
                        action(
                            format!(
                                "The tunnel is connected, but {url} doesn't open WinAssist yet. In Cloudflare, add a published application for that address with the service http://localhost:{port}."
                            ),
                            Some(CLOUDFLARE_DASHBOARD.into()),
                        ),
                    );
                }
                set(&tx, TunnelState::Online(url));
            })));
        } else if line.contains("ERR") || line.contains("not valid") {
            last = line;
        }
    }
    drop(live);
    let status = child.wait().await?;
    let hint = if last.contains("not valid") || last.contains("Unauthorized") {
        "Cloudflare refused the tunnel token; paste it again".to_string()
    } else {
        format!("cloudflared exited ({status}): {last}")
    };
    anyhow::bail!(hint)
}

impl Tunnel {
    /// A permanent `https://….ts.net` address through Tailscale Funnel.
    pub fn tailscale(port: u16) -> Self {
        let (tx, rx) = watch::channel(TunnelState::Starting("looking for Tailscale".into()));
        Self::running(
            rx,
            tokio::spawn(tailscale_loop(find_tailscale, port, tx, RETRY)),
        )
    }

    /// A permanent address on the user's own Cloudflare domain.
    pub fn cloudflare_named(
        bin_dir: PathBuf,
        port: u16,
        hostname: &str,
        token: Option<String>,
    ) -> Self {
        let host = match clean_hostname(hostname) {
            Ok(h) => h,
            Err(e) => return Self::fixed(TunnelState::Failed(e)),
        };
        let Some(token) = token else {
            return Self::fixed(TunnelState::Failed(
                "Paste the Cloudflare tunnel token.".into(),
            ));
        };
        let (tx, rx) = watch::channel(TunnelState::Starting("preparing cloudflared".into()));
        let task = tokio::spawn(async move {
            let url = format!("https://{host}");
            loop {
                let r = match ensure_cloudflared(&bin_dir).await {
                    Ok(bin) => {
                        set(
                            &tx,
                            TunnelState::Starting("connecting to Cloudflare".into()),
                        );
                        run_named(&bin, &token, &url, port, Duration::from_secs(45), &tx).await
                    }
                    Err(e) => Err(e),
                };
                if let Err(e) = r {
                    set(&tx, TunnelState::Failed(e.to_string()));
                }
                tokio::time::sleep(RETRY).await;
            }
        });
        Self::running(rx, task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    #[test]
    fn funnel_urls() {
        assert_eq!(
            parse_funnel_url("https://desk.tail1234.ts.net/").as_deref(),
            Some("https://desk.tail1234.ts.net")
        );
        assert_eq!(
            parse_funnel_url("https://desk.tail1234.ts.net:8443/").as_deref(),
            Some("https://desk.tail1234.ts.net:8443")
        );
        for bad in [
            "|-- proxy http://127.0.0.1:18765",
            "https://evil.example.com/a.ts.net",
            "https://a.ts.net@evil.example.com",
            "http://desk.tail1234.ts.net/",
            "https://.ts.net/",
        ] {
            assert_eq!(parse_funnel_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_tailscales_own_links_are_offered() {
        assert_eq!(
            tailscale_login_url("         https://login.tailscale.com/f/funnel?node=abc")
                .as_deref(),
            Some("https://login.tailscale.com/f/funnel?node=abc")
        );
        assert_eq!(
            tailscale_login_url("https://login.tailscale.com.evil.org/x"),
            None
        );
        assert_eq!(tailscale_login_url(""), None);
    }

    #[test]
    fn tailscale_states() {
        let t = |s: &str| tailscale_todo(s.as_bytes());
        assert_eq!(t(r#"{"BackendState":"Running","AuthURL":""}"#), Ok(None));
        let Ok(Some(TunnelState::NeedsAction { url, .. })) =
            t(r#"{"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/1"}"#)
        else {
            panic!()
        };
        assert_eq!(url.as_deref(), Some("https://login.tailscale.com/a/1"));
        assert!(matches!(
            t(r#"{"BackendState":"Stopped"}"#),
            Ok(Some(TunnelState::NeedsAction { url: None, .. }))
        ));
        assert!(t("nonsense").is_err());
    }

    #[test]
    fn hostnames_and_tokens() {
        assert_eq!(
            clean_hostname(" https://PC.Example.com/ ").unwrap(),
            "pc.example.com"
        );
        for bad in [
            "",
            "localhost",
            "a b.com",
            "x.com/path",
            "-a.com",
            "a..com",
            "http://a.com",
        ] {
            assert!(clean_hostname(bad).is_err(), "{bad}");
        }
        let tok = base64::engine::general_purpose::STANDARD
            .encode(r#"{"a":"acc","t":"0000-11","s":"c2VjcmV0"}"#);
        assert_eq!(clean_token(&format!(" {tok}\n")).unwrap(), tok);
        assert_eq!(
            clean_token(&format!("cloudflared.exe service install {tok}")).unwrap(),
            tok
        );
        assert!(clean_token("cloudflared.exe service install").is_err());
        assert!(clean_token("sk-something").is_err());
    }

    #[cfg(unix)]
    mod with_stand_in_cli {
        use super::*;

        /// A shell script that behaves like the real command-line tool.
        fn script(dir: &Path, body: &str) -> PathBuf {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.join("cli");
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        }

        async fn wait_for(
            rx: &mut watch::Receiver<TunnelState>,
            f: impl FnMut(&TunnelState) -> bool,
        ) -> TunnelState {
            tokio::time::timeout(Duration::from_secs(10), rx.wait_for(f))
                .await
                .expect("state in time")
                .unwrap()
                .clone()
        }

        fn start(find: impl Fn() -> Option<PathBuf> + Send + 'static) -> Tunnel {
            let (tx, rx) = watch::channel(TunnelState::default());
            Tunnel::running(
                rx,
                tokio::spawn(tailscale_loop(find, 18765, tx, Duration::from_millis(50))),
            )
        }

        #[tokio::test]
        async fn asks_to_install_then_continues_once_installed() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("cli");
            let p = path.clone();
            let mut t = start(move || p.is_file().then(|| p.clone()));
            let s = wait_for(&mut t.state, |s| {
                matches!(s, TunnelState::NeedsAction { .. })
            })
            .await;
            assert_eq!(
                s,
                action(
                    "Install Tailscale (free) and sign in. WinAssist does the rest.",
                    Some(TAILSCALE_DOWNLOAD.into())
                )
            );
            script(dir.path(), r#"echo '{"BackendState":"Stopped"}'"#);
            wait_for(&mut t.state, |s| {
                matches!(s, TunnelState::NeedsAction { url: None, .. })
            })
            .await;
        }

        #[tokio::test]
        async fn shows_the_approval_link_and_moves_past_a_taken_port() {
            let dir = tempfile::tempdir().unwrap();
            let args = dir.path().join("args");
            let bin = script(
                dir.path(),
                &format!(
                    r#"if [ "$1" = status ]; then echo '{{"BackendState":"Running"}}'; exit; fi
echo "$@" >> {}
if [ "$2" = --https=443 ]; then echo "listener already exists for port 443" >&2; exit 1; fi
echo "Funnel is not enabled on your tailnet."
echo "         https://login.tailscale.com/f/funnel?node=n1"
exec sleep 30"#,
                    args.display()
                ),
            );
            let mut t = start(move || Some(bin.clone()));
            let s = wait_for(&mut t.state, |s| {
                matches!(s, TunnelState::NeedsAction { .. })
            })
            .await;
            let TunnelState::NeedsAction { url, .. } = s else {
                unreachable!()
            };
            assert_eq!(
                url.as_deref(),
                Some("https://login.tailscale.com/f/funnel?node=n1")
            );
            let seen = std::fs::read_to_string(args).unwrap();
            assert_eq!(
                seen,
                "funnel --https=443 http://127.0.0.1:18765\nfunnel --https=8443 http://127.0.0.1:18765\n"
            );
        }

        #[tokio::test]
        async fn announces_the_address_as_starting_until_it_works() {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            let dir = tempfile::tempdir().unwrap();
            let bin = script(
                dir.path(),
                r#"if [ "$1" = status ]; then echo '{"BackendState":"Running"}'; exit; fi
echo "Available on the internet:"; echo; echo "https://desk.tail0.ts.net/"; echo "|-- proxy http://127.0.0.1:18765"
exec sleep 30"#,
            );
            let mut t = start(move || Some(bin.clone()));
            wait_for(
                &mut t.state,
                |s| matches!(s, TunnelState::Starting(m) if m.contains("go live")),
            )
            .await;
        }

        #[tokio::test]
        async fn named_tunnel_passes_the_token_privately_and_explains_a_bad_one() {
            let dir = tempfile::tempdir().unwrap();
            let bin = script(
                dir.path(),
                &format!(
                    r#"echo "$@|$TUNNEL_TOKEN" > {0}/seen; echo "Provided Tunnel token is not valid." >&2; exit 1"#,
                    dir.path().display()
                ),
            );
            let (tx, _rx) = watch::channel(TunnelState::default());
            let e = run_named(&bin, "tok123", "https://pc.invalid", 1, Duration::ZERO, &tx)
                .await
                .unwrap_err();
            assert!(e.to_string().contains("refused the tunnel token"), "{e}");
            assert_eq!(
                std::fs::read_to_string(dir.path().join("seen")).unwrap(),
                "tunnel --no-autoupdate run|tok123\n"
            );
        }

        #[tokio::test]
        async fn named_tunnel_says_when_the_hostname_is_not_pointed_here() {
            #[allow(deprecated)]
            let _ = rustls::crypto::ring::default_provider().install_default();
            let dir = tempfile::tempdir().unwrap();
            let bin = script(
                dir.path(),
                "echo 'INF Registered tunnel connection connIndex=0' >&2; exec sleep 30",
            );
            let (tx, mut rx) = watch::channel(TunnelState::default());
            let run = tokio::spawn(async move {
                run_named(
                    &bin,
                    "t",
                    "https://pc.invalid",
                    18765,
                    Duration::from_millis(10),
                    &tx,
                )
                .await
            });
            let s = wait_for(&mut rx, |s| matches!(s, TunnelState::NeedsAction { .. })).await;
            let TunnelState::NeedsAction { text, .. } = s else {
                unreachable!()
            };
            assert!(text.contains("http://localhost:18765"), "{text}");
            run.abort();
        }
    }
}
