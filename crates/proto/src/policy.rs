use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Defines what operations an agent on a specific PC is permitted to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccessMode {
    /// Only read files, list directories, and inspect running processes.
    Readonly,
    /// Read/write files and run commands strictly inside the configured workspace root.
    Workspace,
    /// Full filesystem and shell access under the current user account.
    Full,
}

impl AccessMode {
    pub fn allows_write(&self) -> bool {
        matches!(self, AccessMode::Workspace | AccessMode::Full)
    }

    pub fn allows_shell(&self) -> bool {
        matches!(self, AccessMode::Workspace | AccessMode::Full)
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
