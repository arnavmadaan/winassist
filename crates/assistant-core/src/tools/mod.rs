//! The typed tool registry.
//!
//! A tool is a Rust type implementing [`TypedTool`]: its argument struct derives
//! `Deserialize + JsonSchema`, so the JSON Schema sent to the model and the
//! validation of what comes back are generated from the same type.

pub mod paths;

use crate::llm::ToolSpec;
use crate::policy::Risk;
use crate::screen::{ScreenBackend, ScreenSession};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Shared, read-only context every tool call receives.
#[derive(Clone, Default)]
pub struct ToolContext {
    /// Folders file tools may touch. Empty means "no restriction" (tests only).
    pub allowed_roots: Vec<PathBuf>,
    /// App data folder (alarms store, logs, ...).
    pub data_dir: PathBuf,
    /// Screen backend for `screen_*` / `ui_*` / `input_*` tools. `None` outside
    /// overlay sessions (unless "Screen control" is enabled for the chat).
    pub screen: Option<Arc<dyn ScreenBackend>>,
    /// Per-session screen state: target window, consents, stop flag.
    pub session: Option<Arc<ScreenSession>>,
}

impl std::fmt::Debug for ToolContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolContext")
            .field("allowed_roots", &self.allowed_roots)
            .field("data_dir", &self.data_dir)
            .field(
                "screen",
                &self.screen.as_ref().map(|s| s.name().to_string()),
            )
            .field("session", &self.session)
            .finish()
    }
}

/// What the agent learns about a call before running it.
#[derive(Debug, Clone)]
pub struct Assessment {
    pub risk: Risk,
    /// One line a human can approve or deny, e.g. "Delete C:\\Users\\a\\x.txt (to Recycle Bin)".
    pub summary: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("invalid arguments: {0}")]
    InvalidArgs(String),
    #[error("not allowed: {0}")]
    Denied(String),
    #[error("not supported on this platform: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Failed(#[from] anyhow::Error),
}

/// Object-safe tool interface used by the registry and agent.
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    /// Validate arguments and describe the call. Must not have side effects.
    fn assess(&self, args: &Value, ctx: &ToolContext) -> Result<Assessment, ToolError>;
    async fn invoke(&self, args: Value, ctx: &ToolContext) -> Result<Value, ToolError>;
}

/// Ergonomic, strongly typed way to write a tool.
#[async_trait]
pub trait TypedTool: Send + Sync + 'static {
    type Args: DeserializeOwned + JsonSchema + Send + Sync;
    const NAME: &'static str;
    const DESCRIPTION: &'static str;

    /// Validate and classify. Return `Err(ToolError::Denied)` to refuse outright.
    fn assess(&self, args: &Self::Args, ctx: &ToolContext) -> Result<Assessment, ToolError>;
    async fn run(&self, args: Self::Args, ctx: &ToolContext) -> Result<Value, ToolError>;
}

/// Generate an inline (no `$ref`) JSON Schema object for `T`.
pub fn schema_for<T: JsonSchema>() -> Value {
    let settings = schemars::generate::SchemaSettings::draft07().with(|s| {
        s.inline_subschemas = true;
    });
    let schema = settings.into_generator().into_root_schema_for::<T>();
    let mut v = serde_json::to_value(schema).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("$schema");
        o.remove("title");
        o.remove("definitions");
        o.entry("properties")
            .or_insert_with(|| Value::Object(Default::default()));
    }
    v
}

/// Argument names whose values are secrets (e.g. a Wi-Fi password).
pub const SECRET_KEYS: &[&str] = &["password", "passphrase", "secret", "api_key", "token"];

/// Copy of tool arguments with secret values replaced by "••••••", for
/// anything shown to people or written to logs (chat cards, approval dialogs,
/// the phone client). The model and the tool still get the real values.
pub fn redact_secrets(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| {
                    let secret = SECRET_KEYS.contains(&k.to_ascii_lowercase().as_str());
                    let v = if secret && !v.is_null() {
                        Value::String("••••••".into())
                    } else {
                        redact_secrets(v)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(redact_secrets).collect()),
        other => other.clone(),
    }
}

fn parse<A: DeserializeOwned>(args: &Value) -> Result<A, ToolError> {
    if let Some(raw) = args.get("__invalid_json") {
        return Err(ToolError::InvalidArgs(format!(
            "arguments were not valid JSON: {raw}"
        )));
    }
    serde_json::from_value(args.clone()).map_err(|e| ToolError::InvalidArgs(e.to_string()))
}

struct Typed<T>(T);

#[async_trait]
impl<T: TypedTool> Tool for Typed<T> {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: T::NAME.into(),
            description: T::DESCRIPTION.into(),
            parameters: schema_for::<T::Args>(),
        }
    }
    fn assess(&self, args: &Value, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        self.0.assess(&parse::<T::Args>(args)?, ctx)
    }
    async fn invoke(&self, args: Value, ctx: &ToolContext) -> Result<Value, ToolError> {
        let a = parse::<T::Args>(&args)?;
        self.0.run(a, ctx).await
    }
}

#[derive(Default, Clone)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register<T: TypedTool>(&mut self, tool: T) -> &mut Self {
        self.tools
            .insert(T::NAME.to_string(), Arc::new(Typed(tool)));
        self
    }
    pub fn register_dyn(&mut self, tool: Arc<dyn Tool>) -> &mut Self {
        self.tools.insert(tool.spec().name, tool);
        self
    }
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.tools.keys().map(String::as_str)
    }
    pub fn specs(&self, enabled: impl Fn(&str) -> bool) -> Vec<ToolSpec> {
        self.tools
            .iter()
            .filter(|(n, _)| enabled(n))
            .map(|(_, t)| t.spec())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize, JsonSchema)]
    #[allow(dead_code)]
    enum Mode {
        Fast,
        Slow,
    }

    #[derive(Deserialize, JsonSchema)]
    #[allow(dead_code)]
    struct EchoArgs {
        /// Text to echo back.
        text: String,
        mode: Option<Mode>,
    }

    struct Echo;
    #[async_trait]
    impl TypedTool for Echo {
        type Args = EchoArgs;
        const NAME: &'static str = "echo";
        const DESCRIPTION: &'static str = "Echo text";
        fn assess(&self, a: &EchoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
            Ok(Assessment {
                risk: Risk::Safe,
                summary: format!("echo {}", a.text),
            })
        }
        async fn run(&self, a: EchoArgs, _: &ToolContext) -> Result<Value, ToolError> {
            Ok(json!({"text": a.text}))
        }
    }

    #[test]
    fn secrets_are_redacted() {
        let v = json!({"ssid": "Home", "password": "hunter2hunter2", "nested": [{"Token": "abc"}], "token": null});
        let r = redact_secrets(&v);
        assert_eq!(r["ssid"], "Home");
        assert_eq!(r["password"], "••••••");
        assert_eq!(r["nested"][0]["Token"], "••••••");
        assert!(r["token"].is_null());
        assert!(!r.to_string().contains("hunter2"));
    }

    #[tokio::test]
    async fn typed_tool_roundtrip() {
        let mut r = ToolRegistry::new();
        r.register(Echo);
        let spec = &r.specs(|_| true)[0];
        assert_eq!(spec.parameters["type"], "object");
        assert_eq!(
            spec.parameters["properties"]["text"]["description"],
            "Text to echo back."
        );
        assert!(
            !spec.parameters.to_string().contains("$ref"),
            "{}",
            spec.parameters
        );
        let t = r.get("echo").unwrap();
        let ctx = ToolContext::default();
        assert!(t.assess(&json!({"nope": 1}), &ctx).is_err());
        let out = t.invoke(json!({"text": "hi"}), &ctx).await.unwrap();
        assert_eq!(out["text"], "hi");
    }
}
