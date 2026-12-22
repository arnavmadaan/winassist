//! # assistant-core
//!
//! The platform-independent heart of WinAssist:
//!
//! * [`llm`]: a provider-neutral chat + tool-calling interface with DeepSeek,
//!   OpenAI (both via the OpenAI-compatible wire format) and Anthropic Claude.
//! * [`tools`]: the typed tool registry the model calls through function calling.
//! * [`policy`]: risk levels and the confirmation policy for risky actions.
//! * [`agent`]: the agent loop that ties the model, tools and the user together.
//! * [`config`]: user settings persisted as JSON.
//! * [`screen`]: screen-awareness types and the `ScreenBackend` trait ("Sky").
//! * [`speech`]: speech-to-text client and audio helpers for voice input.
//!
//! Nothing in this crate touches Windows APIs, so all of it is unit-tested on
//! any OS. Windows-specific tool implementations live in `assistant-tools`.

pub mod agent;
pub mod config;
pub mod llm;
pub mod policy;
pub mod screen;
pub mod speech;
pub mod tools;

pub use agent::{Agent, AgentEvent, Confirmer};
pub use policy::{Policy, Risk};
pub use tools::{Tool, ToolContext, ToolRegistry, TypedTool};
