//! # assistant-remote
//!
//! Remote access for WinAssist (week 3): pair a phone by QR code, talk to it
//! over an end-to-end encrypted channel, route chat and approvals to it, and
//! stream the screen. See `docs/plans/week3-remote.md` and
//! `docs/features/remote.md`.

pub mod crypto;
pub mod hub;
mod job;
pub mod pairing;
pub mod permanent;
pub mod protocol;
pub mod server;
pub mod settings;
pub mod testpattern;
pub mod tunnel;
#[cfg(windows)]
pub mod winscreen;
