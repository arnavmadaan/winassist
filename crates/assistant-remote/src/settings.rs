//! The phone Settings screen: applying a settings change sent from a phone,
//! and storing a wallpaper picture sent from a phone.

use crate::protocol::{
    ConfigUpdate, ConfigView, MAX_WALLPAPER_BYTES, ProviderInfo, ToolInfo, VoiceView,
};
use assistant_core::config::Config;
use assistant_core::llm::ProviderKind;
use assistant_core::speech::{self, SpeechService};
use base64::Engine;
use std::path::{Path, PathBuf};

/// How many phone pictures to keep in the wallpaper folder.
pub const KEEP_WALLPAPERS: usize = 10;

pub fn providers() -> Vec<ProviderInfo> {
    ProviderKind::ALL
        .iter()
        .map(|k| ProviderInfo {
            kind: *k,
            label: k.label().into(),
            base_url: k.default_base_url().into(),
            models: k.suggested_models().iter().map(|m| m.to_string()).collect(),
        })
        .collect()
}

/// `voice_status`: which speech service is ready, or what is missing.
pub fn view(cfg: &Config, has_key: bool, voice_status: String, tools: &[ToolInfo]) -> ConfigView {
    ConfigView {
        provider: cfg.provider.clone(),
        has_key,
        providers: providers(),
        policy: cfg.policy.clone(),
        allowed_roots: cfg
            .allowed_roots
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        close_to_tray: cfg.close_to_tray,
        start_at_login: cfg.start_at_login,
        remote: cfg.remote.clone(),
        voice: VoiceView {
            service: cfg.voice.service,
            auto_send: cfg.voice.auto_send,
            services: SpeechService::ALL
                .iter()
                .map(|s| (*s, s.label().to_string()))
                .collect(),
            status: voice_status,
        },
        tools: tools.to_vec(),
    }
}

impl ConfigUpdate {
    /// Merge into `current`, checking every field. Phone-access settings
    /// (`current.remote`) are always kept as they are.
    pub fn apply_to(&self, current: &Config, known_tools: &[String]) -> Result<Config, String> {
        let p = &self.provider;
        let model = p.model.trim();
        if model.is_empty() || model.len() > 200 {
            return Err("Enter a model name.".into());
        }
        let url = p.base_url.trim();
        if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 300 {
            return Err(
                "The base URL must start with https:// (or http:// for a local server).".into(),
            );
        }
        let mut roots = vec![];
        for r in &self.allowed_roots {
            let r = r.trim();
            if r.is_empty() {
                continue;
            }
            let path = PathBuf::from(r);
            if !path.is_absolute() || !path.is_dir() {
                return Err(format!("The folder {r} does not exist on the PC."));
            }
            if !roots.contains(&path) {
                roots.push(path);
            }
        }
        if roots.len() > 50 {
            return Err("Too many folders.".into());
        }
        if let Some(k) = &self.api_key {
            let k = k.trim();
            if k.len() < 8 || k.len() > 500 || k.chars().any(char::is_whitespace) {
                return Err("That doesn't look like an API key.".into());
            }
        }
        let mut policy = self.policy.clone();
        policy.disabled_tools.retain(|t| known_tools.contains(t));
        policy.disabled_tools.sort();
        policy.disabled_tools.dedup();
        let mut cfg = current.clone();
        cfg.provider = assistant_core::config::ProviderProfile {
            kind: p.kind,
            base_url: url.into(),
            model: model.into(),
            reasoning: p.reasoning,
            // The phone form doesn't show this; keep the PC's choice.
            supports_images: current.provider.supports_images,
        };
        cfg.policy = policy;
        cfg.allowed_roots = roots;
        cfg.close_to_tray = self.close_to_tray;
        if let Some(on) = self.start_at_login {
            cfg.start_at_login = on;
        }
        if let Some(v) = &self.voice {
            if v.service != cfg.voice.service {
                // An address or model typed for another service doesn't carry over.
                cfg.voice.base_url.clear();
                cfg.voice.model.clear();
            }
            cfg.voice.service = v.service;
            cfg.voice.auto_send = v.auto_send;
        }
        Ok(cfg)
    }
}

/// Decode a recording sent from a phone to 16 kHz mono.
pub fn decode_phone_audio(data_b64: &str) -> Result<Vec<i16>, String> {
    if data_b64.len() > speech::MAX_WAV_BYTES * 4 / 3 + 16 {
        return Err("That recording is too long.".into());
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(data_b64.trim())
        .map_err(|_| "The recording could not be read.".to_string())?;
    let mut audio = speech::decode_wav(&bytes)?;
    audio.truncate((speech::RATE * speech::MAX_SECONDS) as usize);
    if audio.len() < speech::RATE as usize / 5 {
        return Err("That was too short. Tap the microphone, speak, then pause.".into());
    }
    Ok(audio)
}

/// Decode a picture sent from a phone, re-encode it as JPEG (this drops
/// EXIF data such as the photo's location) and save it in `dir`. Older
/// phone pictures beyond [`KEEP_WALLPAPERS`] are deleted.
pub fn save_phone_wallpaper(dir: &Path, data_b64: &str) -> Result<PathBuf, String> {
    let s = data_b64
        .split_once(',')
        .map(|(_, d)| d)
        .unwrap_or(data_b64)
        .trim();
    if s.len() > MAX_WALLPAPER_BYTES * 4 / 3 + 16 {
        return Err("That picture is too big (6 MB at most).".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(s)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s))
        .map_err(|_| "The picture could not be read.".to_string())?;
    let img = image::load_from_memory(&bytes)
        .map_err(|_| "That file is not a JPEG or PNG picture.".to_string())?;
    if img.width() < 16 || img.height() < 16 || img.width() > 16384 || img.height() > 16384 {
        return Err("That picture has an unusual size.".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = format!(
        "phone-{}.jpg",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let path = dir.join(name);
    let rgb = img.to_rgb8();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&path).map_err(|e| e.to_string())?);
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92)
        .encode_image(&rgb)
        .map_err(|e| e.to_string())?;
    drop(out);
    prune(dir);
    Ok(path)
}

fn prune(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut pics: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("phone-") && n.ends_with(".jpg"))
        })
        .collect();
    pics.sort();
    while pics.len() > KEEP_WALLPAPERS {
        let _ = std::fs::remove_file(pics.remove(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use assistant_core::config::Config;

    fn update(cfg: &Config) -> ConfigUpdate {
        ConfigUpdate {
            provider: cfg.provider.clone(),
            policy: cfg.policy.clone(),
            allowed_roots: vec![],
            close_to_tray: false,
            start_at_login: None,
            voice: None,
            api_key: None,
        }
    }

    #[test]
    fn apply_keeps_phone_settings_and_checks_fields() {
        let mut cur = Config::default();
        cur.remote.enabled = true;
        cur.remote.allow_control = false;
        let dir = tempfile::tempdir().unwrap();
        let mut u = update(&cur);
        u.provider.model = " deepseek-v4-pro ".into();
        u.allowed_roots = vec![dir.path().display().to_string(), String::new()];
        u.policy.disabled_tools = vec!["theme_set".into(), "made_up".into()];
        let out = u.apply_to(&cur, &["theme_set".into()]).unwrap();
        assert_eq!(out.provider.model, "deepseek-v4-pro");
        assert_eq!(out.allowed_roots, vec![dir.path().to_path_buf()]);
        assert_eq!(out.policy.disabled_tools, vec!["theme_set".to_string()]);
        assert!(!out.close_to_tray);
        assert_eq!(out.remote, cur.remote);

        let mut bad = update(&cur);
        bad.allowed_roots = vec!["/definitely/not/here".into()];
        assert!(bad.apply_to(&cur, &[]).is_err());
        let mut bad = update(&cur);
        bad.provider.base_url = "file:///etc/passwd".into();
        assert!(bad.apply_to(&cur, &[]).is_err());
        let mut bad = update(&cur);
        bad.provider.model = "  ".into();
        assert!(bad.apply_to(&cur, &[]).is_err());
        let mut bad = update(&cur);
        bad.api_key = Some("short".into());
        assert!(bad.apply_to(&cur, &[]).is_err());
    }

    #[test]
    fn view_hides_keys_and_lists_providers() {
        let v = view(&Config::default(), true, String::new(), &[]);
        assert_eq!(v.providers.len(), ProviderKind::ALL.len());
        let s = serde_json::to_string(&v).unwrap();
        assert!(!s.contains("api_key"));
    }

    #[test]
    fn voice_update_and_phone_audio() {
        use crate::protocol::VoiceUpdate;
        let mut cur = Config::default();
        cur.voice.service = SpeechService::Custom;
        cur.voice.base_url = "http://localhost:9000/v1".into();
        let mut u = update(&cur);
        assert_eq!(u.apply_to(&cur, &[]).unwrap().voice, cur.voice);
        u.voice = Some(VoiceUpdate {
            service: SpeechService::DeepSeek,
            auto_send: false,
        });
        let out = u.apply_to(&cur, &[]).unwrap().voice;
        assert_eq!(out.service, SpeechService::DeepSeek);
        assert!(!out.auto_send && out.base_url.is_empty());
        assert_eq!(out.hotkey, cur.voice.hotkey);

        let b64 = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let one_second = speech::encode_wav(&vec![100; speech::RATE as usize]);
        assert_eq!(decode_phone_audio(&b64(&one_second)).unwrap().len(), 16_000);
        assert!(decode_phone_audio(&b64(&speech::encode_wav(&[1; 100]))).is_err());
        assert!(decode_phone_audio("not audio!").is_err());
        assert!(decode_phone_audio(&"A".repeat(speech::MAX_WAV_BYTES * 2)).is_err());
    }

    #[test]
    fn wallpapers_are_reencoded_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let img =
            image::RgbImage::from_fn(64, 40, |x, y| image::Rgb([x as u8 * 4, y as u8 * 6, 90]));
        let mut png = vec![];
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let data = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        let p = save_phone_wallpaper(dir.path(), &data).unwrap();
        let back = image::open(&p).unwrap();
        assert_eq!((back.width(), back.height()), (64, 40));
        assert!(save_phone_wallpaper(dir.path(), "bm90IGFuIGltYWdl").is_err());
        for _ in 0..KEEP_WALLPAPERS + 3 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            save_phone_wallpaper(dir.path(), &data).unwrap();
        }
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            KEEP_WALLPAPERS
        );
    }
}
