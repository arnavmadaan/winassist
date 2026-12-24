//! Voice input on the PC: record the default microphone, stop when the user
//! stops talking, and hand the audio to the worker for transcription.
//!
//! The microphone is only open between a click (or the talk hotkey) and the
//! end of that one request. Audio stays in memory and is never written to disk.

use crate::theme::{self, Icon, Kind};
use crate::worker::{Command, UiEvent, UiSink};
use assistant_core::speech::{self, Endpointer, Heard, Resampler};
use eframe::egui::{self};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Where the spoken text goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Chat,
    Overlay,
}

pub enum VoiceEvent {
    /// Recording finished; the audio is being turned into text.
    Transcribing { id: u64 },
    Done {
        id: u64,
        result: Result<String, String>,
    },
}

/// 0 = keep recording.
const FINISH: u8 = 1;
const CANCEL: u8 = 2;

/// Shared between the UI and the recording thread.
#[derive(Default)]
struct Control {
    /// 0, FINISH or CANCEL.
    ask: AtomicU8,
    /// Loudness 0..1 as f32 bits.
    level: AtomicU32,
}

struct Active {
    id: u64,
    target: Target,
    control: Arc<Control>,
    started: Instant,
    transcribing: bool,
}

pub struct Voice {
    sink: UiSink,
    cmd: tokio::sync::mpsc::UnboundedSender<Command>,
    next: u64,
    active: Option<Active>,
    error: Option<(Target, String)>,
}

impl Voice {
    pub fn new(sink: UiSink, cmd: tokio::sync::mpsc::UnboundedSender<Command>) -> Self {
        Self {
            sink,
            cmd,
            next: 0,
            active: None,
            error: None,
        }
    }

    #[cfg(windows)] // only the talk hotkey asks
    pub fn is_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn active_for(&self, t: Target) -> bool {
        self.active.as_ref().is_some_and(|a| a.target == t)
    }

    /// Start listening (dropping anything still in progress).
    pub fn start(&mut self, target: Target) {
        self.cancel();
        self.error = None;
        self.next += 1;
        let control = Arc::new(Control::default());
        self.active = Some(Active {
            id: self.next,
            target,
            control: control.clone(),
            started: Instant::now(),
            transcribing: false,
        });
        let (id, sink, cmd) = (self.next, self.sink.clone(), self.cmd.clone());
        std::thread::spawn(move || match record(&control) {
            Ok(Some(audio)) => {
                sink.send(UiEvent::Voice(VoiceEvent::Transcribing { id }));
                let _ = cmd.send(Command::Transcribe {
                    audio,
                    reply: TranscriptTo::Desktop { id },
                });
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("voice: {e}");
                sink.send(UiEvent::Voice(VoiceEvent::Done { id, result: Err(e) }));
            }
        });
    }

    /// The user is done talking: transcribe what was recorded.
    pub fn finish(&mut self) {
        if let Some(a) = &self.active {
            a.control.ask.store(FINISH, Ordering::SeqCst);
        }
    }

    /// Stop and throw the recording away. A transcript that still arrives is ignored.
    pub fn cancel(&mut self) {
        if let Some(a) = self.active.take() {
            a.control.ask.store(CANCEL, Ordering::SeqCst);
        }
    }

    /// The talk hotkey or button: start, or finish what is being recorded.
    pub fn toggle(&mut self, target: Target) {
        if self.active_for(target) {
            self.finish();
        } else {
            self.start(target);
        }
    }

    /// Returns the text to use once it is ready.
    pub fn on_event(&mut self, e: VoiceEvent) -> Option<(Target, String)> {
        let (VoiceEvent::Transcribing { id } | VoiceEvent::Done { id, .. }) = &e;
        let a = self.active.as_mut().filter(|a| a.id == *id)?;
        match e {
            VoiceEvent::Transcribing { .. } => {
                a.transcribing = true;
                None
            }
            VoiceEvent::Done { result, .. } => {
                let target = a.target;
                self.active = None;
                match result {
                    Ok(t) => Some((target, t)),
                    Err(e) => {
                        self.error = Some((target, e));
                        None
                    }
                }
            }
        }
    }

    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// The microphone button on a bar.
    pub fn button(&mut self, ui: &mut egui::Ui, rect: egui::Rect, target: Target) {
        if theme::round(ui, rect, Icon::Mic, "Speak", Kind::OnBarQuiet).clicked() {
            self.toggle(target);
        }
    }

    /// While someone speaks, the bar listens instead of taking text: how loud
    /// they are, and buttons to stop or to be done.
    pub fn listen(&mut self, ui: &mut egui::Ui, bar: egui::Rect, target: Target) {
        let Some(a) = self.active.as_ref().filter(|a| a.target == target) else {
            return;
        };
        let (transcribing, started) = (a.transcribing, a.started);
        let level = f32::from_bits(a.control.level.load(Ordering::Relaxed));
        let mut end = egui::Rect::from_center_size(
            egui::pos2(bar.right() - 32.0, bar.center().y),
            egui::Vec2::splat(44.0),
        );
        if !transcribing {
            if theme::round(ui, end, Icon::Check, "Done", Kind::OnBar).clicked() {
                self.finish();
            }
            end = end.translate(egui::vec2(-48.0, 0.0));
        }
        if theme::round(ui, end, Icon::Cross, "Cancel", Kind::OnBarQuiet).clicked() {
            self.cancel();
        }
        let text = if transcribing {
            "Writing that down…"
        } else {
            "Listening"
        };
        let words = ui.painter().text(
            bar.left_center() + egui::vec2(22.0, 0.0),
            egui::Align2::LEFT_CENTER,
            text,
            theme::regular(18.0),
            egui::Color32::WHITE,
        );
        if !transcribing {
            let wave = egui::Rect::from_min_max(
                egui::pos2(words.right() + 18.0, bar.center().y - 14.0),
                egui::pos2(end.left() - 8.0, bar.center().y + 14.0),
            );
            sound(ui, wave, level, started.elapsed().as_secs_f32());
        }
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }

    /// What went wrong last time, until dismissed.
    pub fn problem(&mut self, ui: &mut egui::Ui, target: Target) {
        if let Some((_, e)) = self.error.as_ref().filter(|(t, _)| *t == target)
            && theme::alert_with(ui, e, Some("Dismiss"))
        {
            self.clear_error();
        }
    }

    pub fn has_problem(&self, target: Target) -> bool {
        self.error.as_ref().is_some_and(|(t, _)| *t == target)
    }
}

/// Small round-ended columns that grow with the loudness.
fn sound(ui: &egui::Ui, bar: egui::Rect, level: f32, t: f32) {
    const STEP: f32 = 7.0;
    for i in 0..(bar.width() / STEP) as usize {
        let wave = 0.55 + 0.45 * (t * 9.0 + i as f32 * 1.7).sin() * (i as f32 * 0.9).cos();
        let h = (bar.height() * (level * 1.6).min(1.0) * wave).max(3.0);
        let c = egui::pos2(bar.left() + 1.5 + i as f32 * STEP, bar.center().y);
        let r = egui::Rect::from_center_size(c, egui::vec2(3.0, h));
        ui.painter().rect_filled(r, 1.5, egui::Color32::WHITE);
    }
}

/// Who asked for a transcript.
pub enum TranscriptTo {
    Desktop { id: u64 },
    Phone { req: u64 },
}

/// Record until the speaker pauses, `control` says so, or the limit is hit.
/// `None` = cancelled.
fn record(control: &Control) -> Result<Option<Vec<i16>>, String> {
    let (tx, rx) = mpsc::channel();
    let (rate, channels, _source) = source::open(tx)?;
    let mut resampler = Resampler::new(rate, channels);
    let mut detector = Endpointer::default();
    let mut audio: Vec<f32> = vec![];
    let mut last_sound = Instant::now();
    let max = (speech::RATE * speech::MAX_SECONDS) as usize;
    loop {
        match control.ask.load(Ordering::SeqCst) {
            CANCEL => return Ok(None),
            FINISH => break,
            _ => {}
        }
        match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(Ok(chunk)) => {
                last_sound = Instant::now();
                let s = resampler.push(&chunk);
                let heard = detector.push(&s);
                audio.extend(s);
                control
                    .level
                    .store(detector.level.to_bits(), Ordering::Relaxed);
                match heard {
                    Heard::Done => break,
                    Heard::Nothing => {
                        return Err("I didn't hear anything. Check which microphone is selected in Windows Settings > System > Sound, and that it isn't muted.".into());
                    }
                    _ if audio.len() >= max => break,
                    _ => {}
                }
            }
            Ok(Err(e)) => return Err(e),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last_sound.elapsed() > Duration::from_secs(4) {
                    return Err("The microphone isn't sending any sound.".into());
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    audio.truncate(max);
    if audio.len() < speech::RATE as usize / 5 {
        return Err("That was too short. Click the microphone, speak, then pause.".into());
    }
    Ok(Some(speech::to_i16(&audio)))
}

/// Interleaved samples, or why recording stopped.
type Chunk = Result<Vec<f32>, String>;

mod source {
    use super::*;

    /// Keeps the microphone open while it lives.
    pub type Guard = Box<dyn std::any::Any>;

    /// Open the microphone. Returns its sample rate and channel count.
    ///
    /// `WINASSIST_MIC_WAV=<file>` plays a 16-bit WAV file instead, at normal
    /// speed and followed by silence (automated tests, and Linux).
    pub fn open(tx: mpsc::Sender<Chunk>) -> Result<(u32, u16, Guard), String> {
        if let Ok(path) = std::env::var("WINASSIST_MIC_WAV") {
            return from_file(&path, tx);
        }
        microphone(tx)
    }

    fn from_file(path: &str, tx: mpsc::Sender<Chunk>) -> Result<(u32, u16, Guard), String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        let samples = speech::decode_wav(&bytes)?;
        std::thread::spawn(move || {
            let silence = std::iter::repeat_n(0i16, speech::RATE as usize * 10);
            let all: Vec<f32> = samples
                .into_iter()
                .chain(silence)
                .map(|s| s as f32 / 32768.0)
                .collect();
            for c in all.chunks(speech::RATE as usize / 50) {
                if tx.send(Ok(c.to_vec())).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Ok((speech::RATE, 1, Box::new(())))
    }

    #[cfg(not(windows))]
    fn microphone(_tx: mpsc::Sender<Chunk>) -> Result<(u32, u16, Guard), String> {
        Err("The microphone is only supported on Windows.".into())
    }

    #[cfg(windows)]
    fn microphone(tx: mpsc::Sender<Chunk>) -> Result<(u32, u16, Guard), String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use cpal::{Error, ErrorKind, SampleFormat};

        const BLOCKED: &str = "Windows is blocking the microphone. Turn on \"Let desktop apps access your microphone\" in Settings > Privacy & security > Microphone.";

        fn explain(e: &Error) -> String {
            // WASAPI refusals arrive as a generic error carrying E_ACCESSDENIED.
            if e.to_string().contains("-2147024891") {
                return BLOCKED.into();
            }
            match e.kind() {
                ErrorKind::PermissionDenied => BLOCKED.into(),
                ErrorKind::DeviceBusy => "Another app is using the microphone exclusively.".into(),
                ErrorKind::DeviceNotAvailable => "The microphone was disconnected.".into(),
                _ => format!("Could not use the microphone: {e}"),
            }
        }

        let device = cpal::default_host().default_input_device().ok_or(
            "No microphone found. Plug one in or turn it on in Windows Settings > System > Sound.",
        )?;
        let config = device.default_input_config().map_err(|e| explain(&e))?;
        let (rate, channels, format) = (
            config.sample_rate(),
            config.channels(),
            config.sample_format(),
        );
        tracing::info!(rate, channels, ?format, "voice: microphone open");

        fn stream<T>(
            device: &cpal::Device,
            config: cpal::StreamConfig,
            tx: mpsc::Sender<Chunk>,
        ) -> Result<cpal::Stream, Error>
        where
            T: cpal::SizedSample,
            f32: cpal::FromSample<T>,
        {
            let errors = tx.clone();
            device.build_input_stream(
                config,
                move |data: &[T], _: &_| {
                    let v = data
                        .iter()
                        .map(|s| <f32 as cpal::FromSample<T>>::from_sample_(*s))
                        .collect();
                    let _ = tx.send(Ok(v));
                },
                move |e| match e.kind() {
                    // Informational: the stream carries on.
                    ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied => {
                        tracing::warn!("voice: {e}")
                    }
                    _ => {
                        let _ = errors.send(Err(explain(&e)));
                    }
                },
                None,
            )
        }
        let c = config.into();
        let s = match format {
            SampleFormat::F32 => stream::<f32>(&device, c, tx),
            SampleFormat::I16 => stream::<i16>(&device, c, tx),
            SampleFormat::I32 => stream::<i32>(&device, c, tx),
            SampleFormat::U8 => stream::<u8>(&device, c, tx),
            f => {
                return Err(format!(
                    "This microphone uses an unsupported sound format ({f})."
                ));
            }
        }
        .map_err(|e| explain(&e))?;
        s.play().map_err(|e| explain(&e))?;
        Ok((rate, channels, Box::new(s)))
    }
}
