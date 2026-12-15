//! Paired phones, one-time pairing tokens and the connection handshake.
//!
//! ```text
//! phone → PC  {"v":1,"device":D_pub,"box": box(PC_pub, D_sec)[Hello]}
//!   Hello::Pair   {token, name, eph}   first time, token from the QR code
//!   Hello::Resume {eph, ts}            later, device must already be paired
//! PC → phone  {"box": box(D_pub, PC_sec)[{eph: E_pc_pub, device_id}]}
//! session = box(E_phone, E_pc)          forward secret, counters per direction
//! ```

use crate::crypto::{self, CryptoError, KeyPair, Session, b64, public_from_b64};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

pub const PROTOCOL_VERSION: u32 = 1;
pub const TOKEN_TTL_MINUTES: i64 = 5;
/// Allowed clock difference for `Hello::Resume`.
pub const MAX_SKEW_SECONDS: i64 = 300;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The phone's long-term public key (base64url).
    pub public_key: String,
    pub paired_at: DateTime<Utc>,
    pub last_seen: Option<DateTime<Utc>>,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PairError {
    #[error("unsupported protocol version")]
    Version,
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error("pairing code is invalid, used or expired; show a new QR code")]
    BadToken,
    #[error("this phone is not paired (or was removed); scan the QR code again")]
    UnknownDevice,
    #[error("phone clock is off by more than 5 minutes")]
    Clock,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HelloFrame {
    pub v: u32,
    pub device: String,
    #[serde(rename = "box")]
    pub sealed: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Hello {
    Pair {
        token: String,
        name: String,
        eph: String,
    },
    Resume {
        eph: String,
        ts: i64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Welcome {
    pub eph: String,
    pub device_id: String,
    pub device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WelcomeFrame {
    #[serde(rename = "box")]
    pub sealed: String,
}

struct PendingToken {
    token: [u8; 16],
    expires: DateTime<Utc>,
}

/// Paired devices persisted in a JSON file, plus at most one live pairing token.
pub struct Pairing {
    path: PathBuf,
    key: KeyPair,
    devices: Mutex<Vec<Device>>,
    token: Mutex<Option<PendingToken>>,
}

impl Pairing {
    pub fn open(path: PathBuf, key: KeyPair) -> Self {
        let devices = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Self {
            path,
            key,
            devices: Mutex::new(devices),
            token: Mutex::new(None),
        }
    }

    pub fn public_key_b64(&self) -> String {
        self.key.public_b64()
    }

    pub fn devices(&self) -> Vec<Device> {
        self.devices.lock().unwrap().clone()
    }

    fn save(&self, devices: &[Device]) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(devices).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    /// Issue a fresh single-use token (replacing any previous one) and return
    /// the URL fragment for the QR code: `v1.<pc public key>.<token>`.
    pub fn new_pairing_fragment(&self, now: DateTime<Utc>) -> String {
        let token = crypto::random_bytes::<16>();
        *self.token.lock().unwrap() = Some(PendingToken {
            token,
            expires: now + Duration::minutes(TOKEN_TTL_MINUTES),
        });
        format!("v1.{}.{}", self.key.public_b64(), b64(&token))
    }

    pub fn cancel_pairing(&self) {
        *self.token.lock().unwrap() = None;
    }

    pub fn pairing_open(&self, now: DateTime<Utc>) -> bool {
        self.token
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|t| t.expires > now)
    }

    pub fn revoke(&self, id: &str) -> bool {
        let mut d = self.devices.lock().unwrap();
        let before = d.len();
        d.retain(|x| x.id != id);
        let changed = d.len() != before;
        if changed {
            self.save(&d);
        }
        changed
    }

    pub fn rename(&self, id: &str, name: &str) -> bool {
        let mut d = self.devices.lock().unwrap();
        let Some(dev) = d.iter_mut().find(|x| x.id == id) else {
            return false;
        };
        dev.name = clean_name(name);
        self.save(&d);
        true
    }

    pub fn is_paired(&self, id: &str) -> bool {
        self.devices.lock().unwrap().iter().any(|d| d.id == id)
    }

    /// Server side of the handshake. Returns the reply frame, the session and
    /// the device, or an error that is safe to show the phone.
    pub fn accept(
        &self,
        frame: &HelloFrame,
        now: DateTime<Utc>,
    ) -> Result<(WelcomeFrame, Session, Device), PairError> {
        if frame.v != PROTOCOL_VERSION {
            return Err(PairError::Version);
        }
        let dpub = public_from_b64(&frame.device)?;
        let longterm = self.key.with(&dpub);
        let hello: Hello = crypto::open_json(&longterm, &frame.sealed)?;
        let device_id = device_id(&frame.device);
        let (eph, device) = match hello {
            Hello::Pair { token, name, eph } => {
                let given = crypto::unb64(&token).map_err(|_| PairError::BadToken)?;
                {
                    let mut t = self.token.lock().unwrap();
                    let ok = t
                        .as_ref()
                        .is_some_and(|p| p.expires > now && crypto::ct_eq(&p.token, &given));
                    if !ok {
                        return Err(PairError::BadToken);
                    }
                    *t = None; // single use
                }
                let mut devices = self.devices.lock().unwrap();
                devices.retain(|d| d.id != device_id);
                let dev = Device {
                    id: device_id.clone(),
                    name: clean_name(&name),
                    public_key: frame.device.clone(),
                    paired_at: now,
                    last_seen: Some(now),
                };
                devices.push(dev.clone());
                self.save(&devices);
                (eph, dev)
            }
            Hello::Resume { eph, ts } => {
                if (now.timestamp() - ts).abs() > MAX_SKEW_SECONDS {
                    return Err(PairError::Clock);
                }
                let mut devices = self.devices.lock().unwrap();
                let dev = devices
                    .iter_mut()
                    .find(|d| d.id == device_id)
                    .ok_or(PairError::UnknownDevice)?;
                dev.last_seen = Some(now);
                let dev = dev.clone();
                self.save(&devices);
                (eph, dev)
            }
        };
        let phone_eph = public_from_b64(&eph)?;
        let mine = KeyPair::generate();
        let welcome = Welcome {
            eph: mine.public_b64(),
            device_id: device.id.clone(),
            device_name: device.name.clone(),
        };
        let reply = WelcomeFrame {
            sealed: crypto::seal_json(&longterm, &welcome),
        };
        Ok((reply, Session::new(mine.with(&phone_eph)), device))
    }
}

/// Short stable id for a device key (first 12 chars of its base64url key are
/// enough to tell a handful of phones apart; the full key is what's checked).
pub fn device_id(public_b64: &str) -> String {
    public_b64.chars().take(12).collect()
}

fn clean_name(n: &str) -> String {
    let s: String = n
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect::<String>()
        .trim()
        .to_string();
    if s.is_empty() { "Phone".into() } else { s }
}

/// Phone side of the handshake, used by tests and the CLI test client.
pub mod client {
    use super::*;

    pub struct Pending {
        pub device: KeyPair,
        eph: KeyPair,
        pc: crypto_box::PublicKey,
    }

    pub fn hello(
        device: &KeyPair,
        pc_pub_b64: &str,
        hello: impl FnOnce(String) -> Hello,
    ) -> Result<(HelloFrame, Pending), CryptoError> {
        let pc = public_from_b64(pc_pub_b64)?;
        let eph = KeyPair::generate();
        let h = hello(eph.public_b64());
        let frame = HelloFrame {
            v: PROTOCOL_VERSION,
            device: device.public_b64(),
            sealed: crypto::seal_json(&device.with(&pc), &h),
        };
        Ok((
            frame,
            Pending {
                device: device.clone(),
                eph,
                pc,
            },
        ))
    }

    pub fn finish(p: &Pending, w: &WelcomeFrame) -> Result<(Session, Welcome), CryptoError> {
        let welcome: Welcome = crypto::open_json(&p.device.with(&p.pc), &w.sealed)?;
        let pc_eph = public_from_b64(&welcome.eph)?;
        Ok((Session::new(p.eph.with(&pc_eph)), welcome))
    }
}

#[cfg(test)]
mod tests {
    use super::client;
    use super::*;
    use serde_json::{Value, json};

    fn setup() -> (tempfile::TempDir, Pairing) {
        let dir = tempfile::tempdir().unwrap();
        let p = Pairing::open(dir.path().join("devices.json"), KeyPair::generate());
        (dir, p)
    }

    fn parse_fragment(f: &str) -> (String, String) {
        let parts: Vec<_> = f.split('.').collect();
        assert_eq!(parts[0], "v1");
        (parts[1].to_string(), parts[2].to_string())
    }

    #[test]
    fn pair_then_resume_then_revoke() {
        let (dir, p) = setup();
        let now = Utc::now();
        let (pc, token) = parse_fragment(&p.new_pairing_fragment(now));
        assert!(p.pairing_open(now));
        let phone = KeyPair::generate();

        let (frame, pending) = client::hello(&phone, &pc, |eph| Hello::Pair {
            token: token.clone(),
            name: "Arnav's\u{7} Pixel".into(),
            eph,
        })
        .unwrap();
        let (welcome, mut server, dev) = p.accept(&frame, now).unwrap();
        assert_eq!(dev.name, "Arnav's Pixel");
        assert!(!p.pairing_open(now), "token is single use");
        let (mut phone_s, w) = client::finish(&pending, &welcome).unwrap();
        assert_eq!(w.device_id, dev.id);
        let m = phone_s.encrypt(&json!({"t": "send", "text": "hi"}));
        assert_eq!(server.decrypt::<Value>(&m).unwrap()["text"], "hi");

        // Same token again fails.
        let (frame2, _) = client::hello(&phone, &pc, |eph| Hello::Pair {
            token: token.clone(),
            name: "x".into(),
            eph,
        })
        .unwrap();
        assert_eq!(p.accept(&frame2, now).err(), Some(PairError::BadToken));

        // Persisted, and resume works after a restart.
        let p2 = Pairing::open(
            dir.path().join("devices.json"),
            KeyPair::from_secret_bytes(p.key.secret_bytes()),
        );
        assert_eq!(p2.devices().len(), 1);
        let (frame3, pending3) = client::hello(&phone, &pc, |eph| Hello::Resume {
            eph,
            ts: now.timestamp(),
        })
        .unwrap();
        let (welcome3, mut server3, _) = p2.accept(&frame3, now).unwrap();
        let (mut phone3, _) = client::finish(&pending3, &welcome3).unwrap();
        let m = server3.encrypt(&json!("pong"));
        assert_eq!(phone3.decrypt::<Value>(&m).unwrap(), "pong");

        // Clock skew is refused.
        let (f, _) = client::hello(&phone, &pc, |eph| Hello::Resume {
            eph,
            ts: now.timestamp() - 3600,
        })
        .unwrap();
        assert_eq!(p2.accept(&f, now).err(), Some(PairError::Clock));

        assert!(p2.revoke(&dev.id));
        let (f, _) = client::hello(&phone, &pc, |eph| Hello::Resume {
            eph,
            ts: now.timestamp(),
        })
        .unwrap();
        assert_eq!(p2.accept(&f, now).err(), Some(PairError::UnknownDevice));
    }

    #[test]
    fn expired_wrong_or_forged() {
        let (_d, p) = setup();
        let now = Utc::now();
        let (pc, token) = parse_fragment(&p.new_pairing_fragment(now));
        let phone = KeyPair::generate();
        // Expired.
        let (f, _) = client::hello(&phone, &pc, |eph| Hello::Pair {
            token: token.clone(),
            name: "p".into(),
            eph,
        })
        .unwrap();
        assert_eq!(
            p.accept(&f, now + Duration::minutes(6)).err(),
            Some(PairError::BadToken)
        );
        // Wrong token.
        let (pc, _) = parse_fragment(&p.new_pairing_fragment(now));
        let (f, _) = client::hello(&phone, &pc, |eph| Hello::Pair {
            token: b64(&[0u8; 16]),
            name: "p".into(),
            eph,
        })
        .unwrap();
        assert_eq!(p.accept(&f, now).err(), Some(PairError::BadToken));
        // Unknown device resuming.
        let (f, _) = client::hello(&phone, &pc, |eph| Hello::Resume {
            eph,
            ts: now.timestamp(),
        })
        .unwrap();
        assert_eq!(p.accept(&f, now).err(), Some(PairError::UnknownDevice));
        // Device key in the frame doesn't match the key that sealed the box.
        let (mut f, _) = client::hello(&phone, &pc, |eph| Hello::Resume {
            eph,
            ts: now.timestamp(),
        })
        .unwrap();
        f.device = KeyPair::generate().public_b64();
        assert!(matches!(p.accept(&f, now), Err(PairError::Crypto(_))));
        // Wrong version.
        f.v = 9;
        assert_eq!(p.accept(&f, now).err(), Some(PairError::Version));
    }
}
