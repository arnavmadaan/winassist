//! Run the phone server with a scripted stand-in for the agent, for trying the
//! phone app in a browser (and for the Playwright test).
//!
//! ```text
//! cargo run -p assistant-remote --example demo -- 18700
//! ```
//! Prints `PAIR_URL=...`; open it in a (phone-sized) browser. With `--tunnel`
//! as second argument the address is a real Cloudflare quick tunnel (needs
//! `cloudflared` on PATH), printed once it works.

use assistant_core::Risk;
use assistant_remote::crypto::KeyPair;
use assistant_remote::hub::Hub;
use assistant_remote::pairing::Pairing;
use assistant_remote::protocol::{PcMsg, PhoneMsg};
use assistant_remote::server::{ServerState, serve};
use assistant_remote::tunnel::{Tunnel, TunnelState};
use std::sync::Arc;
use std::sync::atomic::Ordering;

#[tokio::main]
async fn main() {
    #[allow(deprecated)] // ring is what the app uses too (see main.rs)
    let _ = rustls::crypto::ring::default_provider().install_default();
    let port: u16 = std::env::args()
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(18700);
    let dir = std::env::temp_dir().join(format!("winassist-remote-demo-{port}"));
    let _ = std::fs::remove_dir_all(&dir);
    let pairing = Arc::new(Pairing::open(dir.join("devices.json"), KeyPair::generate()));
    let (hub, mut inbox) = Hub::new();
    *hub.hello.lock().unwrap() = PcMsg::Hello {
        pc_name: "DEMO-PC".into(),
        version: "demo".into(),
        model: "scripted".into(),
        allow_control: true,
    };
    let mut st = ServerState::new(pairing.clone(), hub.clone());
    st.screen = Some(Arc::new(
        assistant_remote::testpattern::TestPattern::default(),
    ));
    st.input = Some(Arc::new(LogInput));
    st.allow_control.store(true, Ordering::SeqCst);
    let l = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();
    tokio::spawn(serve(l, Arc::new(st)));
    hub.publish(PcMsg::User {
        text: "What's using the most memory?".into(),
        from: "Desktop".into(),
    });
    hub.publish(PcMsg::ToolStarted {
        id: "0".into(),
        name: "process_list".into(),
        summary: "List running processes".into(),
        risk: Risk::Safe,
        args: serde_json::json!({}),
    });
    hub.publish(PcMsg::ToolFinished {
        id: "0".into(),
        ok: true,
        output: "{}".into(),
    });
    hub.publish(PcMsg::Assistant {
        text: "Chrome (1.2 GB), Code (800 MB) and Teams (610 MB).".into(),
    });
    hub.publish(PcMsg::TurnDone);
    let mut base = format!("http://127.0.0.1:{port}");
    let tunnel = (std::env::args().nth(2).as_deref() == Some("--tunnel"))
        .then(|| Tunnel::cloudflare(dir.join("bin"), port));
    if let Some(t) = &tunnel {
        let mut state = t.state.clone();
        loop {
            let s = state.borrow_and_update().clone();
            println!("TUNNEL {s:?}");
            if let TunnelState::Online(url) = s {
                base = url;
                break;
            }
            state.changed().await.unwrap();
        }
    }
    println!(
        "PAIR_URL={base}/#{}",
        pairing.new_pairing_fragment(chrono::Utc::now())
    );

    let mut n = 1;
    while let Some(m) = inbox.recv().await {
        if let PhoneMsg::Voice { req, data } = &m.msg {
            // Stand-in for the speech service: prove the audio arrived intact.
            let audio = assistant_remote::settings::decode_phone_audio(data);
            let (ok, text) = match audio {
                Ok(a) => {
                    let peak = a.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                    println!("VOICE samples={} peak={peak}", a.len());
                    (true, "Switch to dark mode".to_string())
                }
                Err(e) => (false, e),
            };
            hub.publish(PcMsg::Transcript {
                req: *req,
                ok,
                text,
                send: ok,
            });
            continue;
        }
        let PhoneMsg::Send { text } = m.msg else {
            if let PhoneMsg::Approve { id, allow } = m.msg
                && let Some(r) = hub.approvals.resolve(id, allow, &m.device)
            {
                hub.publish(r);
            }
            continue;
        };
        hub.publish(PcMsg::User {
            text: text.clone(),
            from: m.device.clone(),
        });
        hub.publish(PcMsg::Thinking);
        let (h, id) = (hub.clone(), n.to_string());
        n += 1;
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            if text.to_lowercase().contains("delete") {
                let req = assistant_core::agent::ConfirmRequest {
                    tool: "files_delete".into(),
                    summary: "Delete C:\\Users\\you\\Downloads\\old-installer.exe (to Recycle Bin)"
                        .into(),
                    risk: Risk::Dangerous,
                    args: serde_json::json!({"path": "Downloads/old-installer.exe"}),
                };
                h.publish(PcMsg::ToolStarted {
                    id: id.clone(),
                    name: req.tool.clone(),
                    summary: req.summary.clone(),
                    risk: req.risk,
                    args: req.args.clone(),
                });
                let (cid, msg, rx) = h.approvals.request(req);
                let _ = cid;
                h.publish(msg);
                if rx.await.unwrap_or(false) {
                    h.publish(PcMsg::ToolFinished {
                        id,
                        ok: true,
                        output: "{}".into(),
                    });
                    h.publish(PcMsg::Assistant {
                        text: "Moved it to the Recycle Bin.".into(),
                    });
                } else {
                    h.publish(PcMsg::ToolDenied { id });
                    h.publish(PcMsg::Assistant {
                        text: "OK, I left it alone.".into(),
                    });
                }
            } else if text.to_lowercase().contains("dark") {
                h.publish(PcMsg::ToolStarted {
                    id: id.clone(),
                    name: "theme_set".into(),
                    summary: "Switch apps and Windows to dark mode".into(),
                    risk: Risk::Normal,
                    args: serde_json::json!({"mode": "dark"}),
                });
                h.publish(PcMsg::ToolFinished {
                    id,
                    ok: true,
                    output: "{}".into(),
                });
                h.publish(PcMsg::Assistant {
                    text: "Done, dark mode is on.".into(),
                });
            } else {
                h.publish(PcMsg::Assistant {
                    text: format!("You said: {text}"),
                });
            }
            h.publish(PcMsg::TurnDone);
        });
    }
}

struct LogInput;
impl assistant_remote::server::InputSink for LogInput {
    fn apply(
        &self,
        ev: &assistant_remote::protocol::InputEvent,
        monitor: usize,
    ) -> Result<(), String> {
        println!("INPUT {monitor} {}", serde_json::to_string(ev).unwrap());
        Ok(())
    }
}
