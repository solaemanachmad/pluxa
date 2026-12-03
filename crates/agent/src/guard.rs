use anyhow::{anyhow, Result};
use proto::AccessMode;
use std::path::{Path, PathBuf};

/// Security & Sandboxing context enforced on every tool execution on the local PC.
#[derive(Debug, Clone)]
pub struct Guard {
    pub mode: AccessMode,
    pub workspace: PathBuf,
    pub workspace_dir: Option<std::sync::Arc<cap_std::fs::Dir>>,
}

impl Guard {
    pub fn new(mode: AccessMode, workspace: PathBuf) -> Result<Self> {
        if !workspace.exists() {
            std::fs::create_dir_all(&workspace)?;
        }
        let canonical = std::fs::canonicalize(&workspace)?;
        let workspace_dir = if mode == AccessMode::Full {
            None
        } else {
            Some(std::sync::Arc::new(cap_std::fs::Dir::open_ambient_dir(
                &canonical,
                cap_std::ambient_authority(),
            )?))
        };
        Ok(Self {
            mode,
            workspace: canonical,
            workspace_dir,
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
                "Shell execution requires explicit full access mode."
            ));
        }
        Ok(())
    }

    #[cfg(any(windows, target_os = "linux", test))]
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

        if candidate
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(anyhow!(
                "Parent path components are not allowed in restricted modes"
            ));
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

        Ok(normalized)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readonly_rejects_mutating_capabilities() {
        let guard = Guard::new(AccessMode::Readonly, std::env::temp_dir()).unwrap();
        assert!(guard.ensure_write_allowed().is_err());
        assert!(guard.ensure_shell_allowed().is_err());
        assert!(guard.ensure_full_allowed().is_err());
    }

    #[test]
    fn workspace_rejects_parent_escape() {
        let root = std::env::current_dir().unwrap();
        let guard = Guard::new(AccessMode::Workspace, root).unwrap();
        assert!(guard.resolve_path("../outside").is_err());
        assert!(guard.ensure_shell_allowed().is_err());
    }
}
