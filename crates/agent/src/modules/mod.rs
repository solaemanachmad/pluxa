pub mod bridge;
pub mod browser;
pub mod clip;
#[cfg(windows)]
pub mod desktop;
#[cfg(target_os = "linux")]
#[path = "desktop_x11.rs"]
pub mod desktop;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
pub mod desktop;
pub mod fs;
pub mod input;
#[cfg(target_os = "linux")]
pub(crate) mod pty_linux;
#[cfg(windows)]
pub(crate) mod pty_windows;
pub mod shell;
pub mod som;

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

    async fn stop_sessions(&self) {}

    /// Executes a tool owned by this module under the enforced Guard policy.
    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value>;
}

pub struct ModuleHost {
    modules: Vec<Arc<dyn Module>>,
}

impl ModuleHost {
    pub fn default_modules() -> Self {
        let mut modules: Vec<Arc<dyn Module>> = vec![
            Arc::new(fs::FsModule),
            Arc::new(shell::ShellModule),
            #[cfg(any(windows, target_os = "macos"))]
            Arc::new(desktop::DesktopModule),
            Arc::new(browser::BrowserModule),
            Arc::new(bridge::BridgeModule),
        ];
        if let Some(clipboard) = clip::ClipboardModule::from_env() {
            modules.push(Arc::new(clipboard));
        }
        #[cfg(target_os = "linux")]
        {
            if desktop::available() {
                modules.push(Arc::new(desktop::DesktopModule));
            }
            if pty_linux::enabled() {
                modules.push(Arc::new(pty_linux::PtyModule::default()));
            }
        }
        #[cfg(windows)]
        {
            if pty_windows::enabled() {
                modules.push(Arc::new(pty_windows::PtyModule::default()));
            }
        }
        Self { modules }
    }

    #[cfg(test)]
    pub fn from_modules(modules: Vec<Arc<dyn Module>>) -> Self {
        Self { modules }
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

    pub async fn stop_sessions(&self) {
        futures::future::join_all(self.modules.iter().map(|module| module.stop_sessions())).await;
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
