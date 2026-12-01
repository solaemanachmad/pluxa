use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};

pub struct FsModule;

#[async_trait]
impl Module for FsModule {
    fn name(&self) -> &'static str {
        "fs"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "files".to_string(),
                description: "List files and directories inside a path on the target machine.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "path": { "type": "string", "description": "Directory path (relative to workspace or absolute)" }
                    },
                    "required": ["path"]
                }),
            },
            ToolSpec {
                name: "read".to_string(),
                description: "Read the text contents of a file on the target machine.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "path": { "type": "string", "description": "File path to read" }
                    },
                    "required": ["path"]
                }),
            },
            ToolSpec {
                name: "write".to_string(),
                description: "Write or overwrite a file on the target machine (requires workspace or full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "path": { "type": "string", "description": "File path to write" },
                        "content": { "type": "string", "description": "Full text content to write" }
                    },
                    "required": ["path", "content"]
                }),
            },
        ]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        let raw_path = args
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or(".");
        let path = guard.resolve_path(raw_path)?;

        match tool {
            "files" | "fs_list" => {
                let mut entries = Vec::new();
                let mut dir = tokio::fs::read_dir(&path).await?;
                while let Some(entry) = dir.next_entry().await? {
                    let meta = entry.metadata().await.ok();
                    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                    entries.push(json!({
                        "name": entry.file_name().to_string_lossy(),
                        "type": if is_dir { "dir" } else { "file" },
                        "size": size,
                    }));
                }
                Ok(json!({
                    "path": path.display().to_string(),
                    "entries": entries
                }))
            }
            "read" | "fs_read" => {
                let content = tokio::fs::read_to_string(&path).await?;
                Ok(json!({
                    "path": path.display().to_string(),
                    "size": content.len(),
                    "content": content,
                }))
            }
            "write" | "fs_write" => {
                guard.ensure_write_allowed()?;
                let content = args
                    .get("content")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("Missing 'content' parameter"))?;
                if let Some(parent) = path.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                tokio::fs::write(&path, content).await?;
                Ok(json!({
                    "path": path.display().to_string(),
                    "bytes_written": content.len(),
                    "status": "saved"
                }))
            }
            other => Err(anyhow!("Unsupported fs tool: {}", other)),
        }
    }
}
