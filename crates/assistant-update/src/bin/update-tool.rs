//! Release-side helper: makes the update key and the signed `latest.json`.
//!
//! ```text
//! update-tool keygen
//! update-tool check-key <public key file>
//!     (fails unless WINASSIST_UPDATE_KEY is the matching private key)
//! update-tool manifest <installer.exe> <version> <download url> <out dir> [notes file]
//!     (private key in WINASSIST_UPDATE_KEY)
//! ```

use assistant_update::{Manifest, parse_private_key, public_key_b64, sha256_file, sign};
use rand::RngCore;
use std::path::Path;

fn private_key() -> anyhow::Result<assistant_update::SigningKey> {
    let key = std::env::var("WINASSIST_UPDATE_KEY")
        .map_err(|_| anyhow::anyhow!("WINASSIST_UPDATE_KEY is not set"))?;
    parse_private_key(&key)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["keygen"] => {
            use base64::Engine;
            let mut seed = [0u8; 32];
            rand::rngs::OsRng.fill_bytes(&mut seed);
            let private = base64::engine::general_purpose::STANDARD.encode(seed);
            println!("private={private}");
            println!("public={}", public_key_b64(&parse_private_key(&private)?));
        }
        ["check-key", file] => {
            if std::fs::read_to_string(file)?.trim() != public_key_b64(&private_key()?) {
                anyhow::bail!("WINASSIST_UPDATE_KEY does not match {file}");
            }
            println!("the update key matches {file}");
        }
        ["manifest", installer, version, url, out, rest @ ..] => {
            let key = private_key()?;
            let (size, sha256) = sha256_file(Path::new(installer))?;
            let m = Manifest {
                version: version.parse()?,
                url: url.to_string(),
                size,
                sha256,
                notes: match rest {
                    [f, ..] => std::fs::read_to_string(f)?.trim().to_string(),
                    [] => String::new(),
                },
            };
            let json = serde_json::to_vec_pretty(&m)?;
            std::fs::write(Path::new(out).join("latest.json"), &json)?;
            std::fs::write(Path::new(out).join("latest.json.sig"), sign(&json, &key))?;
            println!("signed {version} for the key {}", public_key_b64(&key));
        }
        _ => anyhow::bail!(
            "usage: update-tool keygen | check-key <public key file> | manifest <installer> <version> <url> <out dir> [notes file]"
        ),
    }
    Ok(())
}
