//! Run one tool directly, without a model: assess it, then invoke it, and print
//! both as JSON. Used by the Windows CI settings smoke test and for debugging.
//!
//! ```text
//! cargo run -p assistant-tools --example tool -- theme_set '{"mode":"dark"}'
//! cargo run -p assistant-tools --example tool -- --list
//! ```

use assistant_core::tools::ToolContext;
use assistant_tools::alarms::AlarmStore;
use serde_json::{Value, json};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let data = std::env::temp_dir().join("winassist-tool-example");
    let _ = std::fs::create_dir_all(&data);
    let registry = assistant_tools::default_registry(AlarmStore::open(data.join("alarms.json")));
    if args.first().map(String::as_str) == Some("--list") || args.is_empty() {
        for n in registry.names() {
            println!("{n}");
        }
        return;
    }
    let name = &args[0];
    let input: Value = match args.get(1) {
        Some(s) => serde_json::from_str(s).unwrap_or_else(|e| {
            eprintln!("arguments are not JSON: {e}");
            std::process::exit(2)
        }),
        None => json!({}),
    };
    let Some(tool) = registry.get(name) else {
        eprintln!("no tool named {name}");
        std::process::exit(2)
    };
    let ctx = ToolContext {
        allowed_roots: dirs::home_dir().into_iter().collect(),
        data_dir: data,
        ..Default::default()
    };
    let out = match tool.assess(&input, &ctx) {
        Err(e) => json!({ "tool": name, "ok": false, "stage": "assess", "error": e.to_string() }),
        Ok(a) => match tool.invoke(input, &ctx).await {
            Ok(v) => {
                json!({ "tool": name, "ok": true, "risk": a.risk, "summary": a.summary, "result": v })
            }
            Err(e) => {
                json!({ "tool": name, "ok": false, "risk": a.risk, "summary": a.summary, "error": e.to_string() })
            }
        },
    };
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["ok"] != true {
        std::process::exit(1);
    }
}
