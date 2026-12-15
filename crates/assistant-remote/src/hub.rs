//! The hub between the desktop app and connected phones.
//!
//! * `publish` fans a [`PcMsg`] out to every phone and keeps chat messages in
//!   a bounded replay buffer, so a phone that connects mid-conversation sees it.
//! * Phones' messages arrive on `inbox` for the app to act on.
//! * [`Approvals`] lets the desktop dialog and any phone answer the same
//!   approval request; the first answer wins and everyone else is told.

use crate::protocol::{PcMsg, PhoneMsg};
use assistant_core::agent::ConfirmRequest;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use tokio::sync::{broadcast, mpsc, oneshot};

pub const HISTORY_LEN: usize = 300;

/// Something a phone sent, with which device sent it.
#[derive(Debug, Clone)]
pub struct Inbound {
    pub device: String,
    pub msg: PhoneMsg,
}

pub struct Hub {
    out: broadcast::Sender<PcMsg>,
    history: Mutex<VecDeque<PcMsg>>,
    inbox: mpsc::UnboundedSender<Inbound>,
    pub approvals: Approvals,
    connected: AtomicUsize,
    /// Latest hello details (model name etc.) for new connections.
    pub hello: Mutex<PcMsg>,
}

impl Hub {
    pub fn new() -> (std::sync::Arc<Self>, mpsc::UnboundedReceiver<Inbound>) {
        let (out, _) = broadcast::channel(256);
        let (tx, rx) = mpsc::unbounded_channel();
        let hub = std::sync::Arc::new(Self {
            out,
            history: Mutex::new(VecDeque::new()),
            inbox: tx,
            approvals: Approvals::default(),
            connected: AtomicUsize::new(0),
            hello: Mutex::new(PcMsg::Hello {
                pc_name: String::new(),
                version: env!("CARGO_PKG_VERSION").into(),
                model: String::new(),
                allow_control: false,
            }),
        });
        (hub, rx)
    }

    pub fn publish(&self, m: PcMsg) {
        if matches!(m, PcMsg::ChatCleared) {
            self.history.lock().unwrap().clear();
        } else if !m.is_transient() {
            let mut h = self.history.lock().unwrap();
            if h.len() >= HISTORY_LEN {
                h.pop_front();
            }
            h.push_back(m.clone());
        }
        let _ = self.out.send(m);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<PcMsg> {
        self.out.subscribe()
    }

    /// Replay for a newly connected phone: chat history plus approvals that
    /// are still waiting.
    pub fn snapshot(&self) -> Vec<PcMsg> {
        let mut v: Vec<PcMsg> = self.history.lock().unwrap().iter().cloned().collect();
        // Resolved approvals stay in history; re-send only the open ones at the end.
        v.retain(|m| !matches!(m, PcMsg::Confirm { .. }));
        v.extend(self.approvals.open_requests());
        v
    }

    pub fn receive(&self, device: &str, msg: PhoneMsg) {
        let _ = self.inbox.send(Inbound {
            device: device.to_string(),
            msg,
        });
    }

    pub fn phone_connected(&self) -> ConnectionGuard<'_> {
        self.connected.fetch_add(1, Ordering::SeqCst);
        ConnectionGuard(self)
    }
    pub fn phones_connected(&self) -> usize {
        self.connected.load(Ordering::SeqCst)
    }
}

pub struct ConnectionGuard<'a>(&'a Hub);
impl Drop for ConnectionGuard<'_> {
    fn drop(&mut self) {
        self.0.connected.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Pending {
    req: ConfirmRequest,
    tx: oneshot::Sender<bool>,
}

/// Approval requests that can be answered from more than one place.
#[derive(Default)]
pub struct Approvals {
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Pending>>,
}

impl Approvals {
    /// Register a request. Returns its id, the message to broadcast and the
    /// receiver the agent awaits.
    pub fn request(&self, req: ConfirmRequest) -> (u64, PcMsg, oneshot::Receiver<bool>) {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = oneshot::channel();
        let msg = confirm_msg(id, &req);
        self.pending.lock().unwrap().insert(id, Pending { req, tx });
        (id, msg, rx)
    }

    /// Answer a request. Returns the message to broadcast, or `None` if it was
    /// already answered (or never existed).
    pub fn resolve(&self, id: u64, allow: bool, by: &str) -> Option<PcMsg> {
        let p = self.pending.lock().unwrap().remove(&id)?;
        let _ = p.tx.send(allow);
        Some(PcMsg::ConfirmResolved {
            id,
            allow,
            by: by.to_string(),
        })
    }

    pub fn is_pending(&self, id: u64) -> bool {
        self.pending.lock().unwrap().contains_key(&id)
    }

    pub fn open_requests(&self) -> Vec<PcMsg> {
        let p = self.pending.lock().unwrap();
        let mut v: Vec<_> = p.iter().map(|(id, x)| confirm_msg(*id, &x.req)).collect();
        v.sort_by_key(|m| match m {
            PcMsg::Confirm { id, .. } => *id,
            _ => 0,
        });
        v
    }

    /// Deny everything still open (e.g. on Stop / New chat).
    pub fn deny_all(&self, by: &str) -> Vec<PcMsg> {
        let ids: Vec<u64> = self.pending.lock().unwrap().keys().copied().collect();
        ids.into_iter()
            .filter_map(|id| self.resolve(id, false, by))
            .collect()
    }
}

fn confirm_msg(id: u64, r: &ConfirmRequest) -> PcMsg {
    PcMsg::Confirm {
        id,
        tool: r.tool.clone(),
        summary: r.summary.clone(),
        risk: r.risk,
        args: assistant_core::tools::redact_secrets(&r.args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use assistant_core::policy::Risk;
    use serde_json::json;

    fn req() -> ConfirmRequest {
        ConfirmRequest {
            tool: "files_delete".into(),
            summary: "Delete x".into(),
            risk: Risk::Dangerous,
            args: json!({"path": "x"}),
        }
    }

    #[tokio::test]
    async fn first_answer_wins() {
        let (hub, _rx) = Hub::new();
        let (id, msg, rx) = hub.approvals.request(req());
        hub.publish(msg);
        assert!(hub.approvals.is_pending(id));
        assert!(matches!(hub.snapshot().last(), Some(PcMsg::Confirm { .. })));
        let r = hub.approvals.resolve(id, true, "phone").unwrap();
        assert_eq!(
            r,
            PcMsg::ConfirmResolved {
                id,
                allow: true,
                by: "phone".into()
            }
        );
        assert!(hub.approvals.resolve(id, false, "desktop").is_none());
        assert!(rx.await.unwrap());
        assert!(
            !hub.snapshot()
                .iter()
                .any(|m| matches!(m, PcMsg::Confirm { .. }))
        );
    }

    #[tokio::test]
    async fn deny_all_and_dropped_receivers() {
        let (hub, _rx) = Hub::new();
        let (_, _, rx1) = hub.approvals.request(req());
        let (_, _, rx2) = hub.approvals.request(req());
        assert_eq!(hub.approvals.open_requests().len(), 2);
        assert_eq!(hub.approvals.deny_all("stop").len(), 2);
        assert!(!rx1.await.unwrap());
        assert!(!rx2.await.unwrap());
    }

    #[tokio::test]
    async fn history_is_bounded_and_cleared() {
        let (hub, _rx) = Hub::new();
        let mut sub = hub.subscribe();
        hub.publish(PcMsg::Pong);
        assert_eq!(sub.recv().await.unwrap(), PcMsg::Pong);
        for i in 0..(HISTORY_LEN + 10) {
            hub.publish(PcMsg::Assistant {
                text: i.to_string(),
            });
        }
        hub.publish(PcMsg::Thinking);
        let snap = hub.snapshot();
        assert_eq!(snap.len(), HISTORY_LEN);
        assert_eq!(snap[0], PcMsg::Assistant { text: "10".into() });
        hub.publish(PcMsg::ChatCleared);
        assert!(hub.snapshot().is_empty());
    }

    #[tokio::test]
    async fn inbox_and_connections() {
        let (hub, mut rx) = Hub::new();
        hub.receive("dev1", PhoneMsg::Stop);
        let m = rx.recv().await.unwrap();
        assert_eq!(m.device, "dev1");
        assert_eq!(m.msg, PhoneMsg::Stop);
        {
            let _g = hub.phone_connected();
            assert_eq!(hub.phones_connected(), 1);
        }
        assert_eq!(hub.phones_connected(), 0);
    }
}
