//! Headless REPL for trying the agent without the GUI.
//!
//! ```text
//! WINASSIST_DEEPSEEK_API_KEY=sk-... cargo run -p assistant-tools --example cli
//! ```
//! Optional: WINASSIST_PROVIDER=openai|anthropic|custom, WINASSIST_MODEL, WINASSIST_BASE_URL.
//! Risky actions are confirmed on stdin.

use assistant_core::agent::{ConfirmRequest, system_prompt};
use assistant_core::llm::{Message, ProviderKind, ProviderSettings, Reasoning, build_provider};
use assistant_core::tools::ToolContext;
use assistant_core::{Agent, AgentEvent, Confirmer, Policy};
use assistant_tools::alarms::AlarmStore;
use std::io::{BufRead, Write};
use std::sync::Arc;

struct Stdin;
#[async_trait::async_trait]
impl Confirmer for Stdin {
    async fn confirm(&self, r: ConfirmRequest) -> bool {
        print!("\n  ⚠ Allow: {} ? [y/N] ", r.summary);
        std::io::stdout().flush().ok();
        let mut s = String::new();
        std::io::stdin().lock().read_line(&mut s).ok();
        s.trim().eq_ignore_ascii_case("y")
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let kind = match std::env::var("WINASSIST_PROVIDER").as_deref() {
        Ok("openai") => ProviderKind::OpenAi,
        Ok("anthropic") => ProviderKind::Anthropic,
        Ok("custom") => ProviderKind::Custom,
        _ => ProviderKind::DeepSeek,
    };
    let key_var = format!("WINASSIST_{}_API_KEY", kind.id().to_uppercase());
    let provider = build_provider(ProviderSettings {
        kind,
        base_url: std::env::var("WINASSIST_BASE_URL")
            .unwrap_or_else(|_| kind.default_base_url().into()),
        model: std::env::var("WINASSIST_MODEL").unwrap_or_else(|_| kind.default_model().into()),
        api_key: std::env::var(&key_var).unwrap_or_default(),
        reasoning: Reasoning::Off,
        supports_images: kind.default_supports_images(),
    })
    .map_err(|e| anyhow::anyhow!("{e} (set {key_var})"))?;

    let data = assistant_core::config::app_dir();
    let alarms = AlarmStore::open(data.join("alarms-cli.json"));
    let registry = Arc::new(assistant_tools::default_registry(alarms));
    let roots: Vec<_> = dirs::home_dir().into_iter().collect();
    let agent = Agent::new(
        Arc::from(provider),
        registry,
        Policy::default(),
        ToolContext {
            allowed_roots: roots.clone(),
            data_dir: data,
            ..Default::default()
        },
    );
    let mut history = vec![Message::system(system_prompt("the user", &roots))];

    println!("WinAssist CLI · {} · type 'exit' to quit", kind.label());
    loop {
        print!("\n> ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line)? == 0 || line.trim() == "exit" {
            break;
        }
        let started = std::time::Instant::now();
        let emit = |e: AgentEvent| match e {
            AgentEvent::AssistantText(t) => println!("{t}"),
            AgentEvent::ToolStarted { summary, .. } => println!("  → {summary}"),
            AgentEvent::ToolFinished {
                ok: false, output, ..
            } => println!("  ✖ {output}"),
            AgentEvent::ToolDenied { .. } => println!("  ⛔ denied"),
            AgentEvent::Error(e) => println!("  ⚠ {e}"),
            _ => {}
        };
        let _ = agent
            .run_turn(&mut history, line.trim(), &emit, &Stdin)
            .await;
        println!("  ({:.1}s)", started.elapsed().as_secs_f32());
    }
    Ok(())
}
