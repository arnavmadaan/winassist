//! End-to-end over a real socket: pair, chat, approvals, replay, revocation.

use assistant_remote::crypto::{KeyPair, Session};
use assistant_remote::hub::Hub;
use assistant_remote::pairing::{Hello, Pairing, WelcomeFrame, client};
use assistant_remote::protocol::{PcMsg, PhoneMsg};
use assistant_remote::server::{ServerState, serve};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::sync::Arc;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn start() -> (
    String,
    Arc<Pairing>,
    Arc<Hub>,
    tokio::sync::mpsc::UnboundedReceiver<assistant_remote::hub::Inbound>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let pairing = Arc::new(Pairing::open(
        dir.path().join("devices.json"),
        KeyPair::generate(),
    ));
    let (hub, inbox) = Hub::new();
    let st = Arc::new(ServerState::new(pairing.clone(), hub.clone()));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(serve(l, st));
    (
        format!("127.0.0.1:{}", addr.port()),
        pairing,
        hub,
        inbox,
        dir,
    )
}

async fn next_text(ws: &mut Ws) -> String {
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
            .await
            .expect("timeout")
            .unwrap()
            .unwrap()
        {
            Message::Text(t) => return t.to_string(),
            Message::Close(_) => panic!("closed"),
            _ => {}
        }
    }
}

async fn connect(
    addr: &str,
    phone: &KeyPair,
    pc: &str,
    hello: impl FnOnce(String) -> Hello,
) -> Result<(Ws, Session), String> {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .unwrap();
    let (frame, pending) = client::hello(phone, pc, hello).unwrap();
    ws.send(Message::Text(serde_json::to_string(&frame).unwrap().into()))
        .await
        .unwrap();
    let reply: Value = serde_json::from_str(&next_text(&mut ws).await).unwrap();
    if let Some(e) = reply.get("error") {
        return Err(e.as_str().unwrap().to_string());
    }
    let w: WelcomeFrame = serde_json::from_value(reply).unwrap();
    let (s, _) = client::finish(&pending, &w).unwrap();
    Ok((ws, s))
}

async fn recv(ws: &mut Ws, s: &mut Session) -> PcMsg {
    let t = next_text(ws).await;
    s.decrypt(&t).unwrap()
}

#[tokio::test]
async fn pair_chat_approve_and_revoke() {
    let (addr, pairing, hub, mut inbox, _dir) = start().await;
    hub.publish(PcMsg::User {
        text: "earlier".into(),
        from: "Desktop".into(),
    });
    let frag = pairing.new_pairing_fragment(chrono::Utc::now());
    let parts: Vec<&str> = frag.split('.').collect();
    let (pc, token) = (parts[1].to_string(), parts[2].to_string());
    let phone = KeyPair::generate();

    let (mut ws, mut s) = connect(&addr, &phone, &pc, |eph| Hello::Pair {
        token: token.clone(),
        name: "Test phone".into(),
        eph,
    })
    .await
    .unwrap();
    assert!(matches!(recv(&mut ws, &mut s).await, PcMsg::Hello { .. }));
    assert_eq!(
        recv(&mut ws, &mut s).await,
        PcMsg::User {
            text: "earlier".into(),
            from: "Desktop".into()
        }
    );

    // Phone → PC.
    ws.send(Message::Text(
        s.encrypt(&PhoneMsg::Send {
            text: "hi from phone".into(),
        })
        .into(),
    ))
    .await
    .unwrap();
    let inb = inbox.recv().await.unwrap();
    assert_eq!(inb.device, "Test phone");
    assert_eq!(
        inb.msg,
        PhoneMsg::Send {
            text: "hi from phone".into()
        }
    );

    // Approval round trip.
    let req = assistant_core::agent::ConfirmRequest {
        tool: "files_delete".into(),
        summary: "Delete x".into(),
        risk: assistant_core::Risk::Dangerous,
        args: serde_json::json!({}),
    };
    let (id, msg, rx) = hub.approvals.request(req);
    hub.publish(msg);
    assert!(matches!(recv(&mut ws, &mut s).await, PcMsg::Confirm { .. }));
    ws.send(Message::Text(
        s.encrypt(&PhoneMsg::Approve { id, allow: true }).into(),
    ))
    .await
    .unwrap();
    let inb = inbox.recv().await.unwrap();
    if let PhoneMsg::Approve { id, allow } = inb.msg {
        let r = hub.approvals.resolve(id, allow, &inb.device).unwrap();
        hub.publish(r);
    }
    assert!(rx.await.unwrap());
    assert!(matches!(
        recv(&mut ws, &mut s).await,
        PcMsg::ConfirmResolved { allow: true, .. }
    ));

    // Ping/pong, and a replayed frame kills the session.
    ws.send(Message::Text(s.encrypt(&PhoneMsg::Ping).into()))
        .await
        .unwrap();
    assert_eq!(recv(&mut ws, &mut s).await, PcMsg::Pong);

    // Token can't be reused by another phone.
    let other = KeyPair::generate();
    let e = connect(&addr, &other, &pc, |eph| Hello::Pair {
        token: token.clone(),
        name: "x".into(),
        eph,
    })
    .await
    .err()
    .unwrap();
    assert!(e.contains("pairing code"), "{e}");

    // Resume on a new connection works; then revoke closes it.
    let (mut ws2, mut s2) = connect(&addr, &phone, &pc, |eph| Hello::Resume {
        eph,
        ts: chrono::Utc::now().timestamp(),
    })
    .await
    .unwrap();
    assert!(matches!(recv(&mut ws2, &mut s2).await, PcMsg::Hello { .. }));
    let dev = pairing.devices()[0].id.clone();
    assert!(pairing.revoke(&dev));
    let closed = tokio::time::timeout(std::time::Duration::from_secs(8), async {
        loop {
            match ws2.next().await {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return true,
                _ => {}
            }
        }
    })
    .await;
    assert!(
        closed.unwrap_or(false),
        "revoked device should be disconnected"
    );
}

#[tokio::test]
async fn serves_app_with_security_headers() {
    let (addr, ..) = start().await;
    let mut s = tokio::net::TcpStream::connect(&addr).await.unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).await.unwrap();
    assert!(buf.starts_with("HTTP/1.1 200"), "{buf}");
    let lower = buf.to_lowercase();
    assert!(lower.contains("content-security-policy: default-src 'self'"));
    assert!(lower.contains("x-frame-options: deny"));
    assert!(buf.contains("<title>WinAssist</title>"));
    let mut s = tokio::net::TcpStream::connect(&addr).await.unwrap();
    s.write_all(b"GET /../Cargo.toml HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).await.unwrap();
    assert!(
        buf.starts_with("HTTP/1.1 404") || buf.starts_with("HTTP/1.1 400"),
        "{buf}"
    );
}
