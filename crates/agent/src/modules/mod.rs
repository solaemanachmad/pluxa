pub mod bridge;
#[cfg(windows)]
pub mod desktop;
pub mod fs;
pub mod shell;

use crate::guard::Guard;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::Value;
use std::sync::Arc;

/// Universal trait for any Agent capability module (Filesystem, Shell, Bridge, or custom plugins).
/// Adding a new module only requires implementing this trait.
#[async_trait]
pub trait Module: Send + Sync {
    /// Short module identifier (e.g., "fs", "shell", "bridge").
    fn name(&self) -> &'static str;

    /// MCP tool definitions provided by this module.
    fn tools(&self) -> Vec<ToolSpec>;

    /// Executes a tool owned by this module under the enforced Guard policy.
    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value>;
}

pub struct ModuleHost {
    modules: Vec<Arc<dyn Module>>,
}

impl ModuleHost {
    pub fn default_modules() -> Self {
        Self {
            modules: vec![
                Arc::new(fs::FsModule),
                Arc::new(shell::ShellModule),
                #[cfg(windows)]
                Arc::new(desktop::DesktopModule),
                Arc::new(bridge::BridgeModule),
            ],
        }
    }

    pub fn module_names(&self) -> Vec<String> {
        self.modules.iter().map(|m| m.name().to_string()).collect()
    }

    pub fn all_tools(&self) -> Vec<ToolSpec> {
        let mut out = Vec::new();
        for m in &self.modules {
            out.extend(m.tools());
        }
        out
    }

    pub async fn dispatch(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        for m in &self.modules {
            if m.tools().iter().any(|t| t.name == tool) {
                return m.execute(tool, args, guard).await;
            }
        }
        Err(anyhow!("Unknown tool '{}' on this agent", tool))
    }
}
