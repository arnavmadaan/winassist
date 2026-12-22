//! # assistant-update
//!
//! Finding and checking a new WinAssist version.
//!
//! A release carries three files next to each other: the installer,
//! `latest.json` (version, installer address, size, SHA-256, notes) and
//! `latest.json.sig`, an Ed25519 signature over `latest.json`. The app has the
//! public key built in, so a file is only used if it was signed with the
//! private key that the release workflow holds. Whoever can change what the
//! download server sends still can't make the app run anything.
//!
//! This crate never runs the installer; see `assistant-app/src/updater.rs`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
pub use ed25519_dalek::SigningKey;
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// Signed together with the manifest, so a signature made for anything else
/// can't be passed off as an update.
const CONTEXT: &[u8] = b"WinAssist update manifest v1\n";
const MAX_MANIFEST: usize = 64 * 1024;
/// Far above any real installer (about 7 MB today).
const MAX_INSTALLER: u64 = 300 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: Version,
    /// Where to download the installer.
    pub url: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, PartialEq)]
pub enum Check {
    UpToDate,
    /// The feed has no release (yet).
    NothingPublished,
    Available(Manifest),
}

/// Where updates come from and which key must have signed them.
#[derive(Debug, Clone)]
pub struct Feed {
    url: String,
    key: VerifyingKey,
}

pub fn sign(manifest: &[u8], key: &SigningKey) -> String {
    STANDARD.encode(key.sign(&[CONTEXT, manifest].concat()).to_bytes())
}

fn verify(manifest: &[u8], sig_b64: &str, key: &VerifyingKey) -> anyhow::Result<()> {
    let bytes = STANDARD
        .decode(sig_b64.trim())
        .map_err(|_| anyhow::anyhow!("the update signature is unreadable"))?;
    let sig = Signature::from_slice(&bytes)
        .map_err(|_| anyhow::anyhow!("the update signature is unreadable"))?;
    key.verify_strict(&[CONTEXT, manifest].concat(), &sig)
        .map_err(|_| anyhow::anyhow!("the update is not signed by WinAssist; ignoring it"))
}

pub fn parse_public_key(b64: &str) -> anyhow::Result<VerifyingKey> {
    let b: [u8; 32] = STANDARD
        .decode(b64.trim())?
        .try_into()
        .map_err(|_| anyhow::anyhow!("a public key is 32 bytes"))?;
    Ok(VerifyingKey::from_bytes(&b)?)
}

/// The private key is the 32-byte seed, base64.
pub fn parse_private_key(b64: &str) -> anyhow::Result<SigningKey> {
    let b: [u8; 32] = STANDARD
        .decode(b64.trim())
        .map_err(|_| anyhow::anyhow!("the private key is not base64"))?
        .try_into()
        .map_err(|_| anyhow::anyhow!("a private key is 32 bytes"))?;
    Ok(SigningKey::from_bytes(&b))
}

pub fn public_key_b64(k: &SigningKey) -> String {
    STANDARD.encode(k.verifying_key().to_bytes())
}

pub fn sha256_file(path: &Path) -> std::io::Result<(u64, String)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        h.update(&buf[..n]);
    }
    Ok((size, hex(&h.finalize())))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// Is this file exactly the installer the signed manifest describes?
pub fn matches(path: &Path, m: &Manifest) -> bool {
    sha256_file(path).is_ok_and(|(size, sha)| size == m.size && sha == m.sha256)
}

pub fn installer_name(v: &Version) -> String {
    format!("WinAssist-Setup-{v}.exe")
}

fn is_loopback(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|u| u.scheme() == "http" && u.host_str() == Some("127.0.0.1"))
}

impl Feed {
    /// `url` is the address of `latest.json`. Plain http is only accepted for
    /// this PC itself, which the tests use.
    pub fn new(url: &str, public_key_b64: &str) -> anyhow::Result<Self> {
        if !url.starts_with("https://") && !is_loopback(url) {
            anyhow::bail!("the update address must be https");
        }
        Ok(Self {
            url: url.into(),
            key: parse_public_key(public_key_b64)?,
        })
    }

    fn client(&self) -> anyhow::Result<reqwest::Client> {
        Ok(reqwest::Client::builder()
            .user_agent("WinAssist")
            .https_only(!is_loopback(&self.url))
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()?)
    }

    /// Ask the feed for a version newer than `current`.
    pub async fn check(&self, current: &Version) -> anyhow::Result<Check> {
        let c = self.client()?;
        let Some(manifest) = get_small(&c, &self.url).await? else {
            return Ok(Check::NothingPublished);
        };
        let sig = get_small(&c, &format!("{}.sig", self.url))
            .await?
            .ok_or_else(|| anyhow::anyhow!("the update has no signature; ignoring it"))?;
        verify(&manifest, &String::from_utf8_lossy(&sig), &self.key)?;
        let m: Manifest = serde_json::from_slice(&manifest)?;
        if m.size > MAX_INSTALLER {
            anyhow::bail!("the update is unreasonably large; ignoring it");
        }
        // Only ever forwards: an old signed release can't be replayed to
        // bring back a fixed bug.
        Ok(if m.version > *current {
            Check::Available(m)
        } else {
            Check::UpToDate
        })
    }

    /// Download the installer into `dir` and check it against the manifest.
    /// An intact earlier download is reused.
    pub async fn download(&self, m: &Manifest, dir: &Path) -> anyhow::Result<PathBuf> {
        let dest = dir.join(installer_name(&m.version));
        if matches(&dest, m) {
            return Ok(dest);
        }
        tokio::fs::create_dir_all(dir).await?;
        let mut r = self
            .client()?
            .get(&m.url)
            .send()
            .await?
            .error_for_status()?;
        let tmp = dest.with_extension("part");
        let mut f = tokio::fs::File::create(&tmp).await?;
        let mut h = Sha256::new();
        let mut size = 0u64;
        while let Some(chunk) = r.chunk().await? {
            size += chunk.len() as u64;
            if size > m.size {
                break;
            }
            h.update(&chunk);
            f.write_all(&chunk).await?;
        }
        f.sync_all().await?;
        drop(f);
        if size != m.size || hex(&h.finalize()) != m.sha256 {
            let _ = tokio::fs::remove_file(&tmp).await;
            anyhow::bail!("the downloaded update is damaged or was changed; deleted it");
        }
        tokio::fs::rename(&tmp, &dest).await?;
        Ok(dest)
    }
}

/// Fetch a small file; `None` when it doesn't exist.
async fn get_small(c: &reqwest::Client, url: &str) -> anyhow::Result<Option<Vec<u8>>> {
    let mut r = c.get(url).send().await?;
    if r.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    r = r.error_for_status()?;
    let mut out = vec![];
    while let Some(chunk) = r.chunk().await? {
        out.extend_from_slice(&chunk);
        if out.len() > MAX_MANIFEST {
            anyhow::bail!("the update information is too large; ignoring it");
        }
    }
    Ok(Some(out))
}

/// Delete downloaded installers that are not newer than `current`, and
/// unfinished downloads.
pub fn clean_up(dir: &Path, current: &Version) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(rest) = name
            .to_str()
            .and_then(|n| n.strip_prefix("WinAssist-Setup-"))
        else {
            continue;
        };
        let old = rest
            .strip_suffix(".exe")
            .and_then(|v| Version::parse(v).ok())
            .is_some_and(|v| v <= *current);
        if old || rest.ends_with(".part") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Serve fixed files on 127.0.0.1.
    async fn server(files: HashMap<&'static str, Vec<u8>>) -> String {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let files = Arc::new(files);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let files = files.clone();
                tokio::spawn(async move {
                    let mut b = vec![0; 4096];
                    let n = s.read(&mut b).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&b[..n]).into_owned();
                    let path = req.split(' ').nth(1).unwrap_or("").to_string();
                    let (code, body) = match files.get(path.as_str()) {
                        Some(f) => ("200 OK", f.clone()),
                        None => ("404 Not Found", vec![]),
                    };
                    let head = format!(
                        "HTTP/1.1 {code}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = s.write_all(head.as_bytes()).await;
                    let _ = s.write_all(&body).await;
                });
            }
        });
        base
    }

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes(&[n; 32])
    }
    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }
    fn manifest(version: &str, installer: &[u8]) -> Manifest {
        Manifest {
            version: v(version),
            url: String::new(),
            size: installer.len() as u64,
            sha256: hex(&Sha256::digest(installer)),
            notes: "Fixes".into(),
        }
    }
    fn signed(m: &Manifest, k: &SigningKey) -> HashMap<&'static str, Vec<u8>> {
        let json = serde_json::to_vec(m).unwrap();
        let sig = sign(&json, k).into_bytes();
        HashMap::from([("/latest.json", json), ("/latest.json.sig", sig)])
    }
    fn feed(base: &str, k: &SigningKey) -> Feed {
        Feed::new(&format!("{base}/latest.json"), &public_key_b64(k)).unwrap()
    }

    #[tokio::test]
    async fn finds_only_newer_signed_versions() {
        let k = key(1);
        let base = server(signed(&manifest("0.10.0", b"x"), &k)).await;
        let f = feed(&base, &k);
        assert!(
            matches!(f.check(&v("0.9.0")).await.unwrap(), Check::Available(m) if m.version == v("0.10.0"))
        );
        assert_eq!(f.check(&v("0.10.0")).await.unwrap(), Check::UpToDate);
        assert_eq!(f.check(&v("1.0.0")).await.unwrap(), Check::UpToDate);
        // Same files, but the app trusts another key.
        let e = feed(&base, &key(2)).check(&v("0.9.0")).await.unwrap_err();
        assert!(e.to_string().contains("not signed by WinAssist"), "{e}");
    }

    #[tokio::test]
    async fn refuses_changed_or_unsigned_manifests() {
        let k = key(1);
        let mut files = signed(&manifest("0.2.0", b"x"), &k);
        files.insert(
            "/latest.json",
            serde_json::to_vec(&manifest("0.3.0", b"evil")).unwrap(),
        );
        let base = server(files).await;
        assert!(feed(&base, &k).check(&v("0.1.0")).await.is_err());

        let mut files = signed(&manifest("0.2.0", b"x"), &k);
        files.remove("/latest.json.sig");
        let base = server(files).await;
        assert!(feed(&base, &k).check(&v("0.1.0")).await.is_err());

        // A signature over the bare manifest, without our context line.
        let json = serde_json::to_vec(&manifest("0.2.0", b"x")).unwrap();
        let bare = STANDARD.encode(k.sign(&json).to_bytes()).into_bytes();
        let base = server(HashMap::from([
            ("/latest.json", json),
            ("/latest.json.sig", bare),
        ]))
        .await;
        assert!(feed(&base, &k).check(&v("0.1.0")).await.is_err());

        let base = server(HashMap::new()).await;
        assert_eq!(
            feed(&base, &k).check(&v("0.1.0")).await.unwrap(),
            Check::NothingPublished
        );
    }

    #[tokio::test]
    async fn downloads_are_checked_and_reused() {
        let k = key(1);
        let good = vec![7u8; 100_000];
        let base = server(HashMap::from([
            ("/good.exe", good.clone()),
            ("/changed.exe", vec![8u8; 100_000]),
            ("/longer.exe", vec![7u8; 100_001]),
            ("/short.exe", vec![7u8; 10]),
        ]))
        .await;
        let f = feed(&base, &k);
        let dir = tempfile::tempdir().unwrap();
        let mut m = manifest("0.2.0", &good);
        for bad in ["changed", "longer", "short", "missing"] {
            m.url = format!("{base}/{bad}.exe");
            assert!(f.download(&m, dir.path()).await.is_err(), "{bad}");
            assert!(!dir.path().join(installer_name(&m.version)).exists());
        }
        m.url = format!("{base}/good.exe");
        let p = f.download(&m, dir.path()).await.unwrap();
        assert_eq!(p.file_name().unwrap(), "WinAssist-Setup-0.2.0.exe");
        assert!(matches(&p, &m));
        // Already there: not fetched again.
        m.url = format!("{base}/missing.exe");
        assert_eq!(f.download(&m, dir.path()).await.unwrap(), p);
        // Changed on disk since: noticed.
        std::fs::write(&p, b"swapped").unwrap();
        assert!(!matches(&p, &m));
        assert!(f.download(&m, dir.path()).await.is_err());
    }

    #[test]
    fn old_downloads_are_removed() {
        let d = tempfile::tempdir().unwrap();
        for n in ["0.1.0.exe", "0.2.0.exe", "0.3.0.exe", "0.3.0.part"] {
            std::fs::write(d.path().join(format!("WinAssist-Setup-{n}")), b"").unwrap();
        }
        std::fs::write(d.path().join("other.exe"), b"").unwrap();
        clean_up(d.path(), &v("0.2.0"));
        let mut left: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["WinAssist-Setup-0.3.0.exe", "other.exe"]);
    }

    #[test]
    fn feed_must_be_https_and_versions_cannot_be_paths() {
        let pk = public_key_b64(&key(1));
        assert!(Feed::new("http://example.com/latest.json", &pk).is_err());
        assert!(Feed::new("http://127.0.0.1:80@example.com/latest.json", &pk).is_err());
        assert!(
            serde_json::from_str::<Manifest>(
                r#"{"version":"../../x","url":"","size":1,"sha256":""}"#
            )
            .is_err()
        );
    }
}
