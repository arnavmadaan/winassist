//! NaCl `box` (X25519 + XSalsa20-Poly1305), byte-compatible with tweetnacl's
//! `nacl.box`, which the phone app uses. Wire format of a sealed message:
//! `nonce (24 bytes) || ciphertext`, base64url without padding in JSON.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use crypto_box::aead::{Aead, AeadCore, OsRng};
use crypto_box::{PublicKey, SalsaBox, SecretKey};
use serde::{Serialize, de::DeserializeOwned};

pub const NONCE_LEN: usize = 24;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CryptoError {
    #[error("bad encoding")]
    Encoding,
    #[error("message could not be decrypted (wrong key or tampered)")]
    Decrypt,
    #[error("replayed or out-of-order message")]
    Replay,
    #[error("bad message: {0}")]
    Json(String),
}

pub fn b64(bytes: &[u8]) -> String {
    B64.encode(bytes)
}
pub fn unb64(s: &str) -> Result<Vec<u8>, CryptoError> {
    B64.decode(s.trim()).map_err(|_| CryptoError::Encoding)
}

pub fn public_from_b64(s: &str) -> Result<PublicKey, CryptoError> {
    let b: [u8; 32] = unb64(s)?.try_into().map_err(|_| CryptoError::Encoding)?;
    Ok(PublicKey::from(b))
}

/// A long-term or ephemeral X25519 key pair.
#[derive(Clone)]
pub struct KeyPair {
    pub secret: SecretKey,
}

impl KeyPair {
    pub fn generate() -> Self {
        Self {
            secret: SecretKey::generate(&mut OsRng),
        }
    }
    pub fn from_secret_bytes(b: [u8; 32]) -> Self {
        Self {
            secret: SecretKey::from(b),
        }
    }
    pub fn secret_bytes(&self) -> [u8; 32] {
        self.secret.to_bytes()
    }
    pub fn public(&self) -> PublicKey {
        self.secret.public_key()
    }
    pub fn public_b64(&self) -> String {
        b64(self.public().as_bytes())
    }
    /// Precomputed box with a peer (tweetnacl `nacl.box.before`).
    pub fn with(&self, peer: &PublicKey) -> SalsaBox {
        SalsaBox::new(peer, &self.secret)
    }
}

impl std::fmt::Debug for KeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "KeyPair({})", self.public_b64())
    }
}

pub fn seal(b: &SalsaBox, plaintext: &[u8]) -> Vec<u8> {
    let nonce = SalsaBox::generate_nonce(&mut OsRng);
    let ct = b
        .encrypt(&nonce, plaintext)
        .expect("encryption cannot fail");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    out
}

pub fn open(b: &SalsaBox, sealed: &[u8]) -> Result<Vec<u8>, CryptoError> {
    if sealed.len() < NONCE_LEN + 16 {
        return Err(CryptoError::Decrypt);
    }
    let (n, ct) = sealed.split_at(NONCE_LEN);
    let nonce = crypto_box::Nonce::from_slice(n);
    b.decrypt(nonce, ct).map_err(|_| CryptoError::Decrypt)
}

pub fn seal_json<T: Serialize>(b: &SalsaBox, v: &T) -> String {
    b64(&seal(b, &serde_json::to_vec(v).expect("serialisable")))
}

pub fn open_json<T: DeserializeOwned>(b: &SalsaBox, s: &str) -> Result<T, CryptoError> {
    let pt = open(b, &unb64(s)?)?;
    serde_json::from_slice(&pt).map_err(|e| CryptoError::Json(e.to_string()))
}

/// An established session: an ephemeral-ephemeral box plus strictly
/// increasing message counters in both directions (replay protection on top
/// of the random nonces).
pub struct Session {
    b: SalsaBox,
    sent: u64,
    received: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Envelope<T> {
    n: u64,
    m: T,
}

impl Session {
    pub fn new(b: SalsaBox) -> Self {
        Self {
            b,
            sent: 0,
            received: 0,
        }
    }
    pub fn encrypt<T: Serialize>(&mut self, msg: &T) -> String {
        self.sent += 1;
        seal_json(
            &self.b,
            &Envelope {
                n: self.sent,
                m: msg,
            },
        )
    }
    pub fn decrypt<T: DeserializeOwned>(&mut self, s: &str) -> Result<T, CryptoError> {
        let e: Envelope<T> = open_json(&self.b, s)?;
        if e.n <= self.received {
            return Err(CryptoError::Replay);
        }
        self.received = e.n;
        Ok(e.m)
    }
}

/// Constant-time equality for secrets of equal length.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    use rand::RngCore;
    let mut b = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn box_roundtrip_and_tamper() {
        let (a, b) = (KeyPair::generate(), KeyPair::generate());
        let ab = a.with(&b.public());
        let ba = b.with(&a.public());
        let s = seal(&ab, b"hello");
        assert_eq!(open(&ba, &s).unwrap(), b"hello");
        let mut t = s.clone();
        *t.last_mut().unwrap() ^= 1;
        assert_eq!(open(&ba, &t), Err(CryptoError::Decrypt));
        let c = KeyPair::generate();
        assert!(open(&c.with(&a.public()), &s).is_err());
        assert!(open(&ba, &s[..10]).is_err());
    }

    #[test]
    fn session_rejects_replay() {
        let (a, b) = (KeyPair::generate(), KeyPair::generate());
        let mut sa = Session::new(a.with(&b.public()));
        let mut sb = Session::new(b.with(&a.public()));
        let m1 = sa.encrypt(&json!({"t": "one"}));
        let m2 = sa.encrypt(&json!({"t": "two"}));
        assert_eq!(sb.decrypt::<Value>(&m1).unwrap()["t"], "one");
        assert_eq!(sb.decrypt::<Value>(&m2).unwrap()["t"], "two");
        assert_eq!(sb.decrypt::<Value>(&m1), Err(CryptoError::Replay));
        // And the other direction is independent.
        let r = sb.encrypt(&json!(1));
        assert_eq!(sa.decrypt::<Value>(&r).unwrap(), json!(1));
    }

    #[test]
    fn keys_roundtrip() {
        let k = KeyPair::generate();
        let k2 = KeyPair::from_secret_bytes(k.secret_bytes());
        assert_eq!(k.public_b64(), k2.public_b64());
        assert_eq!(public_from_b64(&k.public_b64()).unwrap(), k.public());
        assert!(public_from_b64("short").is_err());
        assert!(ct_eq(b"abc", b"abc") && !ct_eq(b"abc", b"abd") && !ct_eq(b"a", b"ab"));
    }
}
