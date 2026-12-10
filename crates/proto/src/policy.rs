use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Defines what operations an agent on a specific PC is permitted to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessMode {
    /// Only read files, list directories, and inspect running processes.
    Readonly,
    /// Read/write files within the workspace. Shell execution is disabled.
    Workspace,
    /// Full filesystem and shell access under the current user account.
    Full,
}

impl AccessMode {
    pub fn allows_write(&self) -> bool {
        matches!(self, AccessMode::Workspace | AccessMode::Full)
    }

    pub fn allows_shell(&self) -> bool {
        matches!(self, AccessMode::Full)
    }

    pub fn allows_tool(&self, tool: &str) -> bool {
        match tool {
            "run" | "shell_exec" | "pty_session" => self.allows_shell(),
            "write" | "fs_write" | "rename" | "mkdir" | "delete" | "download" => self.allows_write(),
            "screen" | "ui" | "click" | "drag" | "type" | "scroll" | "open" | "clip"
            | "desktop_windows" | "desktop_focus" | "wait" | "browser" => *self == Self::Full,
            _ => true,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            AccessMode::Readonly => "readonly",
            AccessMode::Workspace => "workspace",
            AccessMode::Full => "full",
        }
    }
}

impl FromStr for AccessMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_lowercase().as_str() {
            "readonly" | "read" | "ro" => Ok(AccessMode::Readonly),
            "workspace" | "scoped" | "ws" => Ok(AccessMode::Workspace),
            "full" | "all" => Ok(AccessMode::Full),
            other => Err(format!(
                "Invalid mode '{other}'. Expected: readonly, workspace, or full"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn readonly_denies_mutation_and_shell() {
        assert!(!AccessMode::Readonly.allows_write());
        assert!(!AccessMode::Readonly.allows_shell());
        assert!(!AccessMode::Readonly.allows_tool("mkdir"));
        assert!(!AccessMode::Readonly.allows_tool("delete"));
        assert!(!AccessMode::Readonly.allows_tool("rename"));
        assert!(!AccessMode::Readonly.allows_tool("ui"));
        assert!(!AccessMode::Readonly.allows_tool("browser"));
        assert!(!AccessMode::Workspace.allows_tool("ui"));
        assert!(!AccessMode::Workspace.allows_tool("drag"));
        assert!(!AccessMode::Workspace.allows_tool("browser"));
        assert!(AccessMode::Workspace.allows_tool("mkdir"));
        assert!(AccessMode::Workspace.allows_tool("delete"));
    }
    #[test]
    fn full_mode_preserves_owner_capabilities() {
        assert!(AccessMode::Full.allows_write());
        assert!(AccessMode::Full.allows_shell());
        assert!(AccessMode::Full.allows_tool("ui"));
        assert!(AccessMode::Full.allows_tool("drag"));
        assert!(AccessMode::Full.allows_tool("browser"));
    }
}
