//! Basic system facts the model often needs.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn register(r: &mut ToolRegistry) {
    r.register(SystemInfo);
}

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct SystemInfo;
#[async_trait]
impl TypedTool for SystemInfo {
    type Args = NoArgs;
    const NAME: &'static str = "system_info";
    const DESCRIPTION: &'static str =
        "Get OS version, computer name, uptime, memory use and the user's standard folders.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "Read system information".into(),
        })
    }
    async fn run(&self, _: NoArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let mut s =
            sysinfo::System::new().map_err(|e| ToolError::Failed(anyhow::anyhow!("{e:?}")))?;
        s.refresh_memory();
        Ok(json!({
            "os": sysinfo::System::long_os_version().ok(),
            "computer": sysinfo::System::host_name().ok(),
            "uptime_hours": sysinfo::System::uptime().ok().map(|u| u / 3600),
            "memory_used_gb": format!("{:.1}", s.used_memory() as f64 / 1e9),
            "memory_total_gb": format!("{:.1}", s.total_memory() as f64 / 1e9),
            "folders": {
                "home": dirs::home_dir(), "desktop": dirs::desktop_dir(), "documents": dirs::document_dir(),
                "downloads": dirs::download_dir(), "pictures": dirs::picture_dir(),
            },
            "allowed_folders": ctx.allowed_roots,
        }))
    }
}
