use anyhow::{anyhow, Result};
use proto::AccessMode;
use std::path::{Path, PathBuf};

/// Security & Sandboxing context enforced on every tool execution on the local PC.
#[derive(Debug, Clone)]
pub struct Guard {
    pub mode: AccessMode,
    pub workspace: PathBuf,
}

impl Guard {
    pub fn new(mode: AccessMode, workspace: PathBuf) -> Result<Self> {
        if !workspace.exists() {
            let _ = std::fs::create_dir_all(&workspace);
        }
        let canonical = std::fs::canonicalize(&workspace).unwrap_or(workspace);
        Ok(Self {
            mode,
            workspace: canonical,
        })
    }

    pub fn ensure_write_allowed(&self) -> Result<()> {
        if !self.mode.allows_write() {
            return Err(anyhow!(
                "Operation blocked: This PC agent is running in 'readonly' mode."
            ));
        }
        Ok(())
    }

    pub fn ensure_shell_allowed(&self) -> Result<()> {
        if !self.mode.allows_shell() {
            return Err(anyhow!(
                "Shell execution blocked: This PC agent is running in 'readonly' mode."
            ));
        }
        Ok(())
    }

    pub fn ensure_full_allowed(&self) -> Result<()> {
        if self.mode != AccessMode::Full {
            return Err(anyhow!(
                "Desktop control requires 'full' access mode. Restart agent with mode=full."
            ));
        }
        Ok(())
    }

    /// Resolves a target path and verifies it does not escape the sandbox when in `workspace` mode.
    pub fn resolve_path(&self, input: &str) -> Result<PathBuf> {
        let candidate = Path::new(input);
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.workspace.join(candidate)
        };

        if self.mode == AccessMode::Full {
            return Ok(joined);
        }

        // For Readonly and Workspace modes, enforce both lexical & symlink-resolved boundary
        let normalized = normalize_lexical(&joined);
        let root_norm = normalize_lexical(&self.workspace);

        if !normalized.starts_with(&root_norm) {
            return Err(anyhow!(
                "Sandbox violation: Path '{}' is outside allowed workspace '{}'",
                joined.display(),
                self.workspace.display()
            ));
        }

        if joined.exists() {
            let real = std::fs::canonicalize(&joined)?;
            if !real.starts_with(&self.workspace) {
                return Err(anyhow!(
                    "Sandbox violation: Symlink target '{}' escapes workspace '{}'",
                    real.display(),
                    self.workspace.display()
                ));
            }
        }

        Ok(joined)
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
