use clap::Parser;
use proto::AccessMode;
use std::path::PathBuf;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "agent",
    about = "Pluxa Multi-Device Remote MCP Agent (Windows, Linux, macOS, Container)"
)]
pub struct Cli {
    /// WebSocket URL of your Pluxa Hub (e.g. wss://mcp.pluxa.tech/ws/agent)
    #[arg(long, env = "PLUXA_HUB_WS", default_value = "wss://mcp.pluxa.tech/ws/agent")]
    pub hub: String,

    /// Unique name / ID for this machine or container (e.g. workstation-01, lab-node-02)
    #[arg(long, env = "PLUXA_DEVICE_ID")]
    pub name: Option<String>,

    /// Access permission profile: readonly, workspace, or full
    #[arg(long, env = "PLUXA_MODE", default_value = "workspace")]
    pub mode: AccessMode,

    /// Workspace root folder to sandbox filesystem and terminal operations
    #[arg(long, env = "PLUXA_WORKSPACE", default_value = ".")]
    pub workspace: PathBuf,

    /// Pre-authorized device token or master token (if omitted, runs interactive pairing code flow)
    #[arg(long, env = "PLUXA_TOKEN")]
    pub token: Option<String>,

    /// Ephemeral session mode: do not save device credentials to disk (ideal for shared/public machines)
    #[arg(long, default_value_t = false)]
    pub ephemeral: bool,
}
