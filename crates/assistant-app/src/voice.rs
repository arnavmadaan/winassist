//! Voice input on the PC: record the default microphone, stop when the user
//! stops talking, and hand the audio to the worker for transcription.
//!
//! The microphone is only open between a click (or the talk hotkey) and the
//! end of that one request. Audio stays in memory and is never written to disk.

use crate::theme::{self, Kind};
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

    /// The Speak cell of a bar.
    pub fn cell(&mut self, ui: &mut egui::Ui, rect: egui::Rect, target: Target, kind: Kind) {
        let r = if self.active_for(target) {
            theme::block(ui, rect, "Done", Kind::Danger, theme::semi(15.0))
                .on_hover_text("Stop listening")
        } else {
            theme::block(ui, rect, "Speak", kind, theme::semi(15.0))
                .on_hover_text("Speak instead of typing")
        };
        if r.clicked() {
            self.toggle(target);
        }
    }

    /// A red strip that shows how loud you are, or the last problem. Draws
    /// nothing when idle.
    pub fn status(&mut self, ui: &mut egui::Ui, target: Target) {
        let w = ui.available_width();
        if let Some(a) = self.active.as_ref().filter(|a| a.target == target) {
            let (mut bar, _) = ui.allocate_exact_size(egui::vec2(w, 52.0), egui::Sense::hover());
            theme::slab(ui.painter(), bar, theme::CORAL);
            theme::hline(ui, bar.x_range(), bar.bottom());
            bar.max.y -= theme::WALL;
            let cancel = theme::button_in(ui, &mut bar, "Cancel");
            let text = if a.transcribing {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                "Writing down what you said".to_string()
            } else {
                let t = a.started.elapsed().as_secs_f32();
                format!("Listening {}", t as u32)
            };
            let words = ui.painter().text(
                bar.left_center() + egui::vec2(theme::PAD, 0.0),
                egui::Align2::LEFT_CENTER,
                text,
                theme::display(18.0),
                theme::INK,
            );
            bar.min.x = (words.right() + 18.0).max(bar.left() + 160.0);
            let level = f32::from_bits(a.control.level.load(Ordering::Relaxed));
            let level = if a.transcribing { 0.0 } else { level };
            columns(ui, bar, level, a.started.elapsed().as_secs_f32());
            ui.ctx().request_repaint_after(Duration::from_millis(33));
            if cancel {
                self.cancel();
            }
        } else if let Some((_, e)) = self.error.as_ref().filter(|(t, _)| *t == target) {
            let done = theme::alert_with(ui, e, Some("Dismiss"));
            if done {
                self.clear_error();
            }
        }
    }
}

/// Concrete columns that rise with the loudness, to the end of `bar`.
fn columns(ui: &egui::Ui, bar: egui::Rect, level: f32, t: f32) {
    const STEP: f32 = 14.0;
    let n = (bar.width() / STEP) as usize;
    for i in 0..n {
        let wave = 0.55 + 0.45 * (t * 9.0 + i as f32 * 1.7).sin() * (i as f32 * 0.9).cos();
        let h = 5.0 + (bar.height() - 5.0) * (level * 1.6).min(1.0) * wave;
        let x = bar.left() + i as f32 * STEP;
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(x, bar.bottom() - h.min(bar.height())),
                egui::pos2(x + 9.0, bar.bottom()),
            ),
            0.0,
            theme::INK,
        );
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
