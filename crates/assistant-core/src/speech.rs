//! Speech to text (BYOK): audio helpers, the end-of-speech detector and the
//! transcription client. Recording itself lives in the app (microphone) and
//! the phone page.
//!
//! Everything is sent as 16 kHz mono 16-bit PCM WAV, the one format that
//! DeepSeek, OpenAI and Groq all accept, so no audio encoder is needed.

use crate::llm::ProviderKind;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Sample rate used for detection and upload.
pub const RATE: u32 = 16_000;
/// Longest recording. DeepSeek refuses more than 120 s.
pub const MAX_SECONDS: u32 = 115;
/// Largest WAV accepted from a phone (16 kHz mono for `MAX_SECONDS`, with room
/// for the header).
pub const MAX_WAV_BYTES: usize = (RATE * 2 * MAX_SECONDS) as usize + 4096;

/// Which service turns speech into text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeechService {
    /// The chat provider if it can transcribe, else any other saved key.
    #[default]
    Auto,
    DeepSeek,
    OpenAi,
    Groq,
    /// Any server with an OpenAI-style `/audio/transcriptions` endpoint.
    Custom,
    Off,
}

impl SpeechService {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::DeepSeek,
        Self::OpenAi,
        Self::Groq,
        Self::Custom,
        Self::Off,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::DeepSeek => "deepseek",
            Self::OpenAi => "openai",
            Self::Groq => "groq",
            Self::Custom => "custom",
            Self::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::DeepSeek => "DeepSeek",
            Self::OpenAi => "OpenAI",
            Self::Groq => "Groq (Whisper)",
            Self::Custom => "Custom (OpenAI-compatible)",
            Self::Off => "Off",
        }
    }

    /// The chat provider whose saved key this service shares.
    pub fn chat_provider(self) -> Option<ProviderKind> {
        match self {
            Self::DeepSeek => Some(ProviderKind::DeepSeek),
            Self::OpenAi => Some(ProviderKind::OpenAi),
            _ => None,
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::DeepSeek => "https://api.deepseek.com/v1",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Groq => "https://api.groq.com/openai/v1",
            _ => "",
        }
    }

    /// Empty for DeepSeek, whose endpoint takes no model.
    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-transcribe",
            Self::Groq => "whisper-large-v3-turbo",
            Self::Custom => "whisper-1",
            _ => "",
        }
    }
}

/// Voice input settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    pub service: SpeechService,
    /// Empty = the service's default.
    pub base_url: String,
    /// Empty = the service's default.
    pub model: String,
    /// Send the text as soon as it is transcribed, instead of leaving it in
    /// the box to check first.
    pub auto_send: bool,
    /// Global "talk" hotkey. Empty = none.
    pub hotkey: String,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            service: SpeechService::Auto,
            base_url: String::new(),
            model: String::new(),
            auto_send: true,
            hotkey: "Ctrl+Alt+V".into(),
        }
    }
}

/// A resolved service: where to send audio and with which key.
#[derive(Clone, PartialEq)]
pub struct SpeechTarget {
    pub service: SpeechService,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl VoiceConfig {
    /// Pick the service and its key. `key` looks up a saved key.
    pub fn resolve(
        &self,
        chat: ProviderKind,
        key: impl Fn(SpeechService) -> Option<String>,
    ) -> Result<SpeechTarget, String> {
        let key = |s| key(s).filter(|k| !k.trim().is_empty());
        let (service, api_key) = match self.service {
            SpeechService::Off => {
                return Err("Voice input is off. Turn it on in Settings > Voice.".into());
            }
            SpeechService::Auto => {
                let mut order = vec![
                    SpeechService::DeepSeek,
                    SpeechService::OpenAi,
                    SpeechService::Groq,
                ];
                // The chat provider first (stable sort).
                order.sort_by_key(|s| s.chat_provider() != Some(chat));
                order
                    .into_iter()
                    .find_map(|s| key(s).map(|k| (s, k)))
                    .ok_or(
                        "Voice needs a DeepSeek, OpenAI or Groq API key. Add one in Settings > Voice.",
                    )?
            }
            SpeechService::Custom => (
                SpeechService::Custom,
                key(SpeechService::Custom).unwrap_or_default(),
            ),
            s => (
                s,
                key(s).ok_or_else(|| {
                    format!(
                        "No {} API key saved. Add it in Settings > Voice.",
                        s.label()
                    )
                })?,
            ),
        };
        // Custom addresses and models belong to the service they were typed for.
        let own = self.service != SpeechService::Auto;
        let pick = |v: &str, d: &str| {
            let v = v.trim();
            if own && !v.is_empty() { v } else { d }.to_string()
        };
        let base_url = pick(&self.base_url, service.default_base_url());
        if base_url.is_empty() {
            return Err("Enter the speech server's address in Settings > Voice.".into());
        }
        crate::llm::check_address(&base_url)?;
        Ok(SpeechTarget {
            service,
            base_url,
            model: pick(&self.model, service.default_model()),
            api_key,
        })
    }
}

impl SpeechTarget {
    pub fn url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        match self.service {
            SpeechService::DeepSeek => format!("{base}/tools/asr"),
            _ => format!("{base}/audio/transcriptions"),
        }
    }

    /// Send a WAV and return the text (trimmed, never empty).
    pub async fn transcribe(&self, wav: Vec<u8>) -> Result<String, String> {
        let who = self.service.label();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?;
        let file = reqwest::multipart::Part::bytes(wav)
            .file_name("speech.wav")
            .mime_str("audio/wav")
            .map_err(|e| e.to_string())?;
        let mut form = reqwest::multipart::Form::new().part("file", file);
        if self.service != SpeechService::DeepSeek {
            form = form
                .text("model", self.model.clone())
                .text("response_format", "json");
        }
        let mut req = http.post(self.url()).multipart(form);
        if !self.api_key.is_empty() {
            req = req.bearer_auth(self.api_key.trim());
        }
        let resp = req.send().await.map_err(|e| {
            if e.is_timeout() {
                format!("{who} took too long to transcribe that.")
            } else {
                format!(
                    "Could not reach {who} for speech recognition: {}",
                    e.without_url()
                )
            }
        })?;
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        if status != 200 {
            return Err(explain(who, status, &body));
        }
        #[derive(Deserialize)]
        struct Reply {
            text: String,
        }
        let r: Reply = serde_json::from_str(&body)
            .map_err(|_| format!("{who} sent an unexpected reply to the recording."))?;
        let text = r.text.trim();
        if text.is_empty() {
            return Err(NOT_HEARD.into());
        }
        Ok(text.to_string())
    }
}

pub const NOT_HEARD: &str =
    "I didn't catch any words. Try again a little closer to the microphone.";

fn explain(who: &str, status: u16, body: &str) -> String {
    match status {
        401 | 403 => format!("{who} refused the API key for speech recognition."),
        402 => format!("Your {who} account is out of credit."),
        404 => format!("{who} has no speech recognition at that address or model."),
        413 => "That recording is too long.".into(),
        429 | 503 => format!("{who} is busy right now. Try again in a moment."),
        _ => {
            let detail = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| {
                    let e = v.get("error").unwrap_or(&v);
                    e.get("message")
                        .or(Some(e))
                        .and_then(|m| m.as_str())
                        .map(|m| m.chars().take(200).collect::<String>())
                })
                .unwrap_or_default();
            format!("{who} could not transcribe that (error {status}). {detail}")
                .trim()
                .to_string()
        }
    }
}

// ------------------------------------------------------------------- audio

/// 16-bit mono WAV at [`RATE`].
pub fn encode_wav(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut v = Vec::with_capacity(44 + samples.len() * 2);
    v.extend(b"RIFF");
    v.extend((36 + data).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(1u16.to_le_bytes()); // PCM
    v.extend(1u16.to_le_bytes()); // mono
    v.extend(RATE.to_le_bytes());
    v.extend((RATE * 2).to_le_bytes());
    v.extend(2u16.to_le_bytes());
    v.extend(16u16.to_le_bytes());
    v.extend(b"data");
    v.extend(data.to_le_bytes());
    for s in samples {
        v.extend(s.to_le_bytes());
    }
    v
}

/// Read a 16-bit PCM WAV (any rate and channel count) as 16 kHz mono.
pub fn decode_wav(b: &[u8]) -> Result<Vec<i16>, String> {
    let bad = || "That is not a 16-bit PCM WAV recording.".to_string();
    let u16_at = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if b.get(..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return Err(bad());
    }
    let mut format = None;
    let mut i = 12usize;
    while let (Some(id), Some(len)) = (b.get(i..i + 4), u32_at(i + 4)) {
        let start = i + 8;
        // Recorders that stream leave a too-large length; stop at the end.
        let end = start.saturating_add(len as usize).min(b.len());
        if id == b"fmt " {
            let (tag, ch) = (
                u16_at(start).ok_or_else(bad)?,
                u16_at(start + 2).ok_or_else(bad)?,
            );
            let (rate, bits) = (
                u32_at(start + 4).ok_or_else(bad)?,
                u16_at(start + 14).ok_or_else(bad)?,
            );
            // 0xFFFE is WAVE_FORMAT_EXTENSIBLE, which Windows writes for PCM too.
            if !matches!(tag, 1 | 0xFFFE)
                || bits != 16
                || !(1..=8).contains(&ch)
                || !(8_000..=192_000).contains(&rate)
            {
                return Err(bad());
            }
            format = Some((ch, rate));
        } else if id == b"data" {
            let (ch, rate) = format.ok_or_else(bad)?;
            let samples: Vec<f32> = b[start..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c) as f32 / 32768.0)
                .collect();
            let mut r = Resampler::new(rate, ch);
            return Ok(to_i16(&r.push(&samples)));
        }
        i = end + (len as usize & 1);
    }
    Err(bad())
}

pub fn to_i16(s: &[f32]) -> Vec<i16> {
    s.iter()
        .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
        .collect()
}

/// Streaming down-mix and resample to 16 kHz mono. Each output sample is the
/// average of the input it covers, which also filters out most of what 16 kHz
/// can't hold; plenty for speech.
pub struct Resampler {
    channels: usize,
    /// Input samples per output sample.
    step: f64,
    /// Position in the current output sample, in input samples.
    pos: f64,
    acc: f64,
    partial: Vec<f32>,
}

impl Resampler {
    pub fn new(rate: u32, channels: u16) -> Self {
        Self {
            channels: channels.max(1) as usize,
            step: rate.max(1) as f64 / RATE as f64,
            pos: 0.0,
            acc: 0.0,
            partial: vec![],
        }
    }

    /// Interleaved input in, 16 kHz mono out.
    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        self.partial.extend_from_slice(input);
        let frames = self.partial.len() / self.channels;
        let mut out = Vec::with_capacity((frames as f64 / self.step) as usize + 1);
        for f in self.partial[..frames * self.channels].chunks_exact(self.channels) {
            let v = f.iter().map(|x| *x as f64).sum::<f64>() / self.channels as f64;
            // This input sample covers one unit; hand it to the outputs it overlaps.
            let mut left = 1.0f64;
            while left > 1e-9 {
                let take = left.min(self.step - self.pos);
                self.acc += v * take;
                self.pos += take;
                left -= take;
                if self.pos >= self.step - 1e-9 {
                    out.push((self.acc / self.step) as f32);
                    self.pos = 0.0;
                    self.acc = 0.0;
                }
            }
        }
        self.partial.drain(..frames * self.channels);
        out
    }
}

/// What the end-of-speech detector thinks so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// Nobody has spoken yet.
    Waiting,
    Speaking,
    /// Speech, then a pause: the sentence is finished.
    Done,
    /// Nothing said for a while: give up.
    Nothing,
}

/// Finds the end of a spoken request from loudness alone: 20 ms frames against
/// a threshold that follows the room's background noise. `web/voice.js` has
/// the same algorithm for phones; keep the constants in step.
pub struct Endpointer {
    frame: Vec<f32>,
    noise: f32,
    /// Recent loudness (0..1) for the level meter.
    pub level: f32,
    loud_ms: u32,
    quiet_ms: u32,
    total_ms: u32,
    spoke: bool,
}

const FRAME: usize = RATE as usize / 50;
const FRAME_MS: u32 = 20;
/// Pause that ends a request.
pub const END_SILENCE_MS: u32 = 1300;
/// Give up when nobody speaks for this long.
pub const NO_SPEECH_MS: u32 = 8000;
/// Speech shorter than this is a click or a cough.
const MIN_SPEECH_MS: u32 = 120;

impl Default for Endpointer {
    fn default() -> Self {
        Self {
            frame: Vec::with_capacity(FRAME),
            noise: 0.01,
            level: 0.0,
            loud_ms: 0,
            quiet_ms: 0,
            total_ms: 0,
            spoke: false,
        }
    }
}

impl Endpointer {
    pub fn push(&mut self, samples: &[f32]) -> Heard {
        let mut state = self.state();
        for s in samples {
            self.frame.push(*s);
            if self.frame.len() == FRAME && !matches!(state, Heard::Done | Heard::Nothing) {
                state = self.frame_done();
            }
            if self.frame.len() >= FRAME {
                self.frame.clear();
            }
        }
        state
    }

    fn frame_done(&mut self) -> Heard {
        let rms = (self.frame.iter().map(|v| v * v).sum::<f32>() / FRAME as f32).sqrt();
        self.total_ms += FRAME_MS;
        self.level = self.level * 0.7 + (rms * 6.0).min(1.0) * 0.3;
        // Background noise: drops quickly to quiet frames, rises slowly.
        self.noise = if rms < self.noise {
            self.noise * 0.8 + rms * 0.2
        } else {
            (self.noise * 1.002).min(0.05)
        };
        let threshold = (self.noise * 3.0).clamp(0.004, 0.06);
        if rms > threshold {
            self.loud_ms += FRAME_MS;
            self.quiet_ms = 0;
            self.spoke |= self.loud_ms >= MIN_SPEECH_MS;
        } else {
            self.quiet_ms += FRAME_MS;
            if self.quiet_ms > 200 && !self.spoke {
                self.loud_ms = 0;
            }
        }
        self.state()
    }

    fn state(&self) -> Heard {
        if self.spoke && self.quiet_ms >= END_SILENCE_MS {
            Heard::Done
        } else if self.spoke {
            Heard::Speaking
        } else if self.total_ms >= NO_SPEECH_MS {
            Heard::Nothing
        } else {
            Heard::Waiting
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn tone(ms: u32, amp: f32) -> Vec<f32> {
        (0..RATE * ms / 1000)
            .map(|i| (i as f32 * 0.17).sin() * amp)
            .collect()
    }

    #[test]
    fn resolves_the_service() {
        let c = VoiceConfig::default();
        let only = |want: SpeechService| {
            move |s: SpeechService| (s == want).then(|| format!("k-{}", s.id()))
        };
        let t = c
            .resolve(ProviderKind::DeepSeek, |s| Some(format!("k-{}", s.id())))
            .unwrap();
        assert_eq!(t.service, SpeechService::DeepSeek);
        assert_eq!(t.url(), "https://api.deepseek.com/v1/tools/asr");
        let t = c
            .resolve(ProviderKind::OpenAi, |s| Some(format!("k-{}", s.id())))
            .unwrap();
        assert_eq!(t.service, SpeechService::OpenAi);
        assert_eq!(t.model, "gpt-transcribe");
        // Claude can't transcribe: fall back to any other saved key.
        let t = c
            .resolve(ProviderKind::Anthropic, only(SpeechService::Groq))
            .unwrap();
        assert_eq!(t.api_key, "k-groq");
        assert_eq!(
            t.url(),
            "https://api.groq.com/openai/v1/audio/transcriptions"
        );
        assert!(c.resolve(ProviderKind::Anthropic, |_| None).is_err());

        let mut c = VoiceConfig {
            service: SpeechService::Custom,
            ..Default::default()
        };
        assert!(c.resolve(ProviderKind::DeepSeek, |_| None).is_err());
        c.base_url = "http://localhost:9000/v1/".into();
        let t = c.resolve(ProviderKind::DeepSeek, |_| None).unwrap();
        assert_eq!(t.url(), "http://localhost:9000/v1/audio/transcriptions");
        c.service = SpeechService::Off;
        assert!(c.resolve(ProviderKind::DeepSeek, |_| None).is_err());
    }

    #[test]
    fn wav_round_trip_and_rejects_junk() {
        let s: Vec<i16> = (0..1600).map(|i| (i * 7 % 2000) as i16).collect();
        let w = encode_wav(&s);
        assert_eq!(w.len(), 44 + 3200);
        let back = decode_wav(&w).unwrap();
        assert_eq!(back.len(), s.len());
        assert!(back.iter().zip(&s).all(|(a, b)| (a - b).abs() <= 1));
        assert!(decode_wav(b"RIFFxxxxWAVE").is_err());
        assert!(decode_wav(b"OggS").is_err());
        let mut eight_bit = w.clone();
        eight_bit[34] = 8;
        assert!(decode_wav(&eight_bit).is_err());
        // Never panics on truncated input.
        for n in 0..60 {
            let _ = decode_wav(&w[..n]);
        }
    }

    #[test]
    fn resamples_in_pieces_and_downmixes() {
        // 48 kHz stereo, one second, fed in odd-sized pieces.
        let input: Vec<f32> = (0..48_000).flat_map(|_| [0.5f32, -0.1]).collect();
        let mut r = Resampler::new(48_000, 2);
        let out: Vec<f32> = input.chunks(1001).flat_map(|c| r.push(c)).collect();
        assert!((out.len() as i64 - 16_000).abs() <= 1, "{}", out.len());
        assert!(out.iter().all(|v| (v - 0.2).abs() < 1e-4));
        let mut r = Resampler::new(44_100, 1);
        let n = r.push(&vec![0.3; 44_100]).len() as i64;
        assert!((n - 16_000).abs() <= 1, "{n}");
        let mut r = Resampler::new(8_000, 1);
        assert_eq!(r.push(&vec![0.3; 8_000]).len(), 16_000);
    }

    #[test]
    fn stops_after_speech_and_a_pause() {
        let mut e = Endpointer::default();
        assert_eq!(e.push(&tone(1000, 0.001)), Heard::Waiting);
        assert_eq!(e.push(&tone(800, 0.1)), Heard::Speaking);
        // A short pause between words doesn't end it.
        assert_eq!(e.push(&tone(600, 0.001)), Heard::Speaking);
        assert_eq!(e.push(&tone(500, 0.1)), Heard::Speaking);
        assert_eq!(e.push(&tone(1400, 0.001)), Heard::Done);
    }

    #[test]
    fn copes_with_noise_clicks_and_silence() {
        // Speaking right away, over a noisy fan.
        let mut e = Endpointer::default();
        assert_eq!(e.push(&tone(700, 0.15)), Heard::Speaking);
        assert_eq!(e.push(&tone(1500, 0.012)), Heard::Done);
        // A click alone isn't speech.
        let mut e = Endpointer::default();
        e.push(&tone(300, 0.001));
        e.push(&tone(40, 0.5));
        assert_eq!(e.push(&tone(2000, 0.001)), Heard::Waiting);
        assert_eq!(e.push(&tone(6000, 0.0)), Heard::Nothing);
    }

    /// One-shot HTTP server; returns the raw request.
    async fn serve_once(
        status: &'static str,
        body: &'static str,
    ) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", l.local_addr().unwrap());
        let h = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = vec![];
            let mut chunk = [0u8; 8192];
            loop {
                let n = s.read(&mut chunk).await.unwrap();
                buf.extend(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_lowercase();
                if let Some(h) = text.find("\r\n\r\n")
                    && let Some(len) = text[..h]
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: ")?.parse::<usize>().ok())
                    && String::from_utf8_lossy(&buf[..h]).len() == h
                    && buf.len() >= h + 4 + len
                {
                    break;
                }
                assert!(n > 0, "closed early");
            }
            let r = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(r.as_bytes()).await.unwrap();
            buf
        });
        (url, h)
    }

    fn target(service: SpeechService, base_url: String) -> SpeechTarget {
        SpeechTarget {
            service,
            base_url,
            model: service.default_model().into(),
            api_key: "sk-test".into(),
        }
    }

    #[tokio::test]
    async fn wire_format_per_service() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let wav = encode_wav(&[1, 2, 3]);
        let (url, h) = serve_once(
            "200 OK",
            r#"{"request_id":"r","text":" Open Notepad. ","duration_ms":900}"#,
        )
        .await;
        let t = target(SpeechService::DeepSeek, url);
        assert_eq!(t.transcribe(wav.clone()).await.unwrap(), "Open Notepad.");
        let req = String::from_utf8_lossy(&h.await.unwrap()).to_string();
        assert!(req.starts_with("POST /v1/tools/asr "), "{req}");
        assert!(req.to_lowercase().contains("authorization: bearer sk-test"));
        assert!(req.contains("name=\"file\"; filename=\"speech.wav\""));
        assert!(req.contains("RIFF") && !req.contains("name=\"model\""));

        let (url, h) = serve_once("200 OK", r#"{"text":"hi","languages":[]}"#).await;
        let t = target(SpeechService::OpenAi, url);
        assert_eq!(t.transcribe(wav.clone()).await.unwrap(), "hi");
        let req = String::from_utf8_lossy(&h.await.unwrap()).to_string();
        assert!(req.starts_with("POST /v1/audio/transcriptions "));
        assert!(req.contains("name=\"model\"") && req.contains("gpt-transcribe"));
    }

    #[tokio::test]
    async fn errors_are_readable() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        for (status, body, want) in [
            ("401 Unauthorized", "{}", "refused the API key"),
            ("429 Too Many Requests", "{}", "busy"),
            (
                "400 Bad Request",
                r#"{"error":{"message":"bad audio"}}"#,
                "bad audio",
            ),
            ("200 OK", r#"{"text":"  "}"#, "didn't catch"),
            ("200 OK", "<html>", "unexpected reply"),
        ] {
            let (url, _h) = serve_once(status, body).await;
            let e = target(SpeechService::Groq, url)
                .transcribe(encode_wav(&[0; 10]))
                .await
                .unwrap_err();
            assert!(e.contains(want), "{status}: {e}");
            assert!(!e.contains("sk-test"));
        }
    }
}
