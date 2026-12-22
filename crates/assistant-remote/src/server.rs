//! Local HTTP + WebSocket server: serves the phone app and runs one encrypted
//! session per connected phone. It binds to 127.0.0.1 by default; a tunnel
//! (see [`crate::tunnel`]) makes it reachable from the internet.

use crate::crypto::Session;
use crate::hub::Hub;
use crate::pairing::{HelloFrame, Pairing};
use crate::protocol::{InputEvent, MonitorInfo, PcMsg, PhoneMsg};
use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;

#[derive(rust_embed::Embed)]
#[folder = "web/"]
struct Assets;

/// Captures the screen for the phone viewer.
pub trait ScreenSource: Send + Sync {
    /// The monitors, primary first.
    fn monitors(&self) -> Vec<MonitorInfo>;
    /// JPEG bytes, width, height of one monitor.
    fn capture(&self, monitor: usize, max_width: u32) -> Result<(Vec<u8>, u32, u32), String>;
    /// Keep the PC awake until the returned guard is dropped.
    fn keep_awake(&self) -> Option<Box<dyn Send>> {
        None
    }
}

/// Applies remote input. Only called when control is allowed.
pub trait InputSink: Send + Sync {
    /// Coordinates in `ev` are relative to `monitor`.
    fn apply(&self, ev: &InputEvent, monitor: usize) -> Result<(), String>;
}

pub struct ServerState {
    pub pairing: Arc<Pairing>,
    pub hub: Arc<Hub>,
    pub screen: Option<Arc<dyn ScreenSource>>,
    pub input: Option<Arc<dyn InputSink>>,
    pub allow_control: Arc<AtomicBool>,
    failures: Mutex<VecDeque<Instant>>,
}

impl ServerState {
    pub fn new(pairing: Arc<Pairing>, hub: Arc<Hub>) -> Self {
        Self {
            pairing,
            hub,
            screen: None,
            input: None,
            allow_control: Arc::new(AtomicBool::new(false)),
            failures: Mutex::new(VecDeque::new()),
        }
    }

    /// Too many failed handshakes in the last minute: refuse new ones for a while.
    fn throttled(&self) -> bool {
        let mut f = self.failures.lock().unwrap();
        while f
            .front()
            .is_some_and(|t| t.elapsed() > Duration::from_secs(60))
        {
            f.pop_front();
        }
        f.len() >= 20
    }
    fn record_failure(&self) {
        self.failures.lock().unwrap().push_back(Instant::now());
    }
}

pub fn router(state: Arc<ServerState>) -> Router {
    Router::new()
        .route("/ws", get(ws))
        .fallback(get(asset))
        .with_state(state)
}

/// Serve on `listener` until the task is dropped.
pub async fn serve(
    listener: tokio::net::TcpListener,
    state: Arc<ServerState>,
) -> std::io::Result<()> {
    axum::serve(listener, router(state)).await
}

async fn asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(file) = Assets::get(path) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let mut r = file.data.into_owned().into_response();
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(file.metadata.mimetype())
            .unwrap_or(HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

async fn ws(State(st): State<Arc<ServerState>>, up: WebSocketUpgrade) -> Response {
    // Room for a wallpaper picture sent from the phone (base64 + encryption).
    up.max_message_size(10 * 1024 * 1024)
        .on_upgrade(move |socket| async move {
            if let Err(e) = session(socket, st).await {
                tracing::info!("phone session ended: {e}");
            }
        })
}

async fn send_plain(tx: &mut (impl SinkExt<Message> + Unpin), v: serde_json::Value) {
    let _ = tx.send(Message::Text(v.to_string().into())).await;
}

async fn session(socket: WebSocket, st: Arc<ServerState>) -> anyhow::Result<()> {
    let (mut tx, mut rx) = socket.split();
    if st.throttled() {
        send_plain(
            &mut tx,
            serde_json::json!({"error": "too many attempts; wait a minute"}),
        )
        .await;
        return Ok(());
    }
    // 1. Handshake.
    let first = tokio::time::timeout(Duration::from_secs(15), rx.next()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        anyhow::bail!("no hello");
    };
    let hello: HelloFrame = match serde_json::from_str(&text) {
        Ok(h) => h,
        Err(_) => {
            st.record_failure();
            send_plain(&mut tx, serde_json::json!({"error": "bad hello"})).await;
            anyhow::bail!("bad hello");
        }
    };
    let (welcome, mut s, device) = match st.pairing.accept(&hello, chrono::Utc::now()) {
        Ok(x) => x,
        Err(e) => {
            st.record_failure();
            send_plain(&mut tx, serde_json::json!({"error": e.to_string()})).await;
            anyhow::bail!("handshake refused: {e}");
        }
    };
    send_plain(&mut tx, serde_json::to_value(&welcome)?).await;
    tracing::info!(device = %device.name, "phone connected");
    let _guard = st.hub.phone_connected();

    // 2. Subscribe first so nothing is missed, then replay.
    let mut sub = st.hub.subscribe();
    let send = |s: &mut Session, m: &PcMsg| Message::Text(s.encrypt(m).into());
    let hello_msg = st.hub.hello.lock().unwrap().clone();
    tx.send(send(&mut s, &hello_msg)).await?;
    for m in st.hub.snapshot() {
        tx.send(send(&mut s, &m)).await?;
    }

    // 3. Screen stream state for this phone.
    let mut screen_on = false;
    let mut max_width = 1280u32;
    let mut monitor = 0usize;
    let mut awake: Option<Box<dyn Send>> = None;
    let mut flow = FrameFlow::default();
    let mut frame_tick = tokio::time::interval(Duration::from_millis(250));
    frame_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut revoke_check = tokio::time::interval(Duration::from_secs(5));

    loop {
        tokio::select! {
            incoming = rx.next() => {
                let Some(Ok(msg)) = incoming else { break };
                let Message::Text(t) = msg else {
                    if matches!(msg, Message::Close(_)) { break } else { continue }
                };
                let m: PhoneMsg = match s.decrypt(&t) {
                    Ok(m) => m,
                    Err(e) => anyhow::bail!("bad frame from {}: {e}", device.name),
                };
                match m {
                    PhoneMsg::Ping => tx.send(send(&mut s, &PcMsg::Pong)).await?,
                    PhoneMsg::Screen { on, fps: f, max_width: w, monitor: m } => {
                        screen_on = on && st.screen.is_some();
                        if on && st.screen.is_none() {
                            tx.send(send(&mut s, &PcMsg::ScreenError { text: "screen sharing is not available on this PC".into() })).await?;
                        }
                        if let Some(src) = st.screen.as_ref().filter(|_| screen_on) {
                            let list = src.monitors();
                            monitor = if m < list.len() { m } else { 0 };
                            if awake.is_none() {
                                awake = src.keep_awake();
                            }
                            tx.send(send(&mut s, &PcMsg::Monitors { list, current: monitor })).await?;
                        } else {
                            awake = None;
                        }
                        flow.restart();
                        let fps = f.unwrap_or(4).clamp(1, 10);
                        max_width = w.unwrap_or(1280).clamp(320, 2560);
                        frame_tick = tokio::time::interval(Duration::from_millis(1000 / fps as u64));
                        frame_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    }
                    PhoneMsg::FrameAck { seq } => flow.ack(seq),
                    PhoneMsg::Input(ev) => {
                        let allowed = st.allow_control.load(Ordering::SeqCst);
                        match (&st.input, allowed) {
                            (Some(sink), true) => {
                                let sink = sink.clone();
                                let r = tokio::task::spawn_blocking(move || sink.apply(&ev, monitor)).await?;
                                if let Err(e) = r {
                                    tx.send(send(&mut s, &PcMsg::ScreenError { text: e })).await?;
                                }
                                // Show the effect soon instead of at the next regular frame.
                                frame_tick.reset_after(Duration::from_millis(80));
                            }
                            _ => tx.send(send(&mut s, &PcMsg::ScreenError {
                                text: "remote control is off; turn it on in WinAssist Settings > Phone".into(),
                            })).await?,
                        }
                    }
                    other => st.hub.receive(&device.name, other),
                }
            }
            out = sub.recv() => {
                match out {
                    Ok(m) => tx.send(send(&mut s, &m)).await?,
                    Err(RecvError::Lagged(_)) => {
                        // Too far behind: resync from the snapshot.
                        tx.send(send(&mut s, &PcMsg::ChatCleared)).await?;
                        for m in st.hub.snapshot() {
                            tx.send(send(&mut s, &m)).await?;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
            _ = frame_tick.tick(), if screen_on => {
                if !flow.may_send() { continue }
                let src = st.screen.clone().expect("checked");
                let w = max_width;
                match tokio::task::spawn_blocking(move || src.capture(monitor, w)).await? {
                    Ok((jpeg, w, h)) => {
                        let Some(seq) = flow.next(&jpeg) else { continue };
                        let m = PcMsg::Frame { seq, w, h, jpeg: crate::crypto::b64(&jpeg) };
                        tx.send(send(&mut s, &m)).await?;
                    }
                    Err(e) => {
                        screen_on = false;
                        tx.send(send(&mut s, &PcMsg::ScreenError { text: e })).await?;
                    }
                }
            }
            _ = revoke_check.tick() => {
                if !st.pairing.is_paired(&device.id) {
                    tracing::info!(device = %device.name, "device removed; closing");
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Decides which frames one phone gets: none that look like the last one, and
/// none while two are still on their way.
#[derive(Default)]
struct FrameFlow {
    seq: u64,
    /// `None` until the phone acknowledges its first frame (older phone pages
    /// never do; they get every frame).
    acked: Option<u64>,
    last_sent: Option<Instant>,
    last_hash: Option<u64>,
}

impl FrameFlow {
    const MAX_IN_FLIGHT: u64 = 2;
    /// Give up waiting for a lost acknowledgement after this long.
    const STALL: Duration = Duration::from_secs(4);

    fn ack(&mut self, seq: u64) {
        if seq <= self.seq {
            self.acked = self.acked.max(Some(seq));
        }
    }
    /// The next frame is sent even if it looks the same (new viewer/monitor).
    fn restart(&mut self) {
        self.last_hash = None;
    }
    fn may_send(&self) -> bool {
        self.acked
            .is_none_or(|a| self.seq - a < Self::MAX_IN_FLIGHT)
            || self.last_sent.is_none_or(|t| t.elapsed() > Self::STALL)
    }
    /// The number for this frame, or `None` if it shows nothing new.
    fn next(&mut self, jpeg: &[u8]) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        jpeg.hash(&mut h);
        let hash = Some(h.finish());
        if hash == self.last_hash {
            return None;
        }
        self.last_hash = hash;
        self.last_sent = Some(Instant::now());
        self.seq += 1;
        Some(self.seq)
    }
}

/// Render `text` as a QR code into an RGBA image (black on white, 4-module quiet zone).
pub fn qr_rgba(text: &str, scale: usize) -> Option<(Vec<u8>, usize)> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).ok()?;
    let w = code.width();
    let colors = code.to_colors();
    let quiet = 4;
    let n = (w + 2 * quiet) * scale;
    let mut img = vec![255u8; n * n * 4];
    for y in 0..w {
        for x in 0..w {
            if colors[y * w + x] == qrcode::Color::Dark {
                for dy in 0..scale {
                    for dx in 0..scale {
                        let px = (x + quiet) * scale + dx;
                        let py = (y + quiet) * scale + dy;
                        let i = (py * n + px) * 4;
                        img[i..i + 3].copy_from_slice(&[0, 0, 0]);
                    }
                }
            }
        }
    }
    Some((img, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_skip_repeats_and_wait_for_a_slow_phone() {
        let mut f = FrameFlow::default();
        assert_eq!(f.next(b"a"), Some(1));
        assert_eq!(f.next(b"a"), None, "nothing changed");
        f.restart();
        assert_eq!(f.next(b"a"), Some(2), "a new viewer needs a frame");
        assert_eq!(f.next(b"b"), Some(3));
        assert!(
            f.may_send(),
            "a phone that never acknowledges gets them all"
        );
        f.ack(1);
        assert!(!f.may_send(), "two frames are still on their way");
        f.ack(2);
        assert!(f.may_send());
        f.ack(99); // nonsense from the phone is ignored
        assert_eq!(f.next(b"c"), Some(4));
        assert!(!f.may_send());
        f.last_sent = Instant::now().checked_sub(Duration::from_secs(5));
        assert!(
            f.may_send(),
            "a lost acknowledgement must not freeze the picture"
        );
    }
}
