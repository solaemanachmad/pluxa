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
                annotations: None,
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
                annotations: None,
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
                annotations: None,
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
                const MAX_BYTES: usize = 25 * 1024 * 1024;
                let bytes = tokio::fs::read(&path).await?;
                if bytes.len() > MAX_BYTES {
                    return Err(anyhow!(
                        "File exceeds 25 MB transfer limit ({} bytes)",
                        bytes.len()
                    ));
                }
                let force_binary = args
                    .get("binary")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if force_binary {
                    return Ok(json!({
                        "path": path.display().to_string(),
                        "size": bytes.len(),
                        "encoding": "base64",
                        "content_base64": data_encoding::BASE64.encode(&bytes),
                    }));
                }
                match String::from_utf8(bytes) {
                    Ok(content) => Ok(json!({
                        "path": path.display().to_string(),
                        "size": content.len(),
                        "encoding": "utf8",
                        "content": content,
                    })),
                    Err(err) => {
                        let raw = err.into_bytes();
                        Ok(json!({
                            "path": path.display().to_string(),
                            "size": raw.len(),
                            "encoding": "base64",
                            "content_base64": data_encoding::BASE64.encode(&raw),
                        }))
                    }
                }
            }
            "write" | "fs_write" => {
                guard.ensure_write_allowed()?;
                if let Some(parent) = path.parent() {
                    tokio::fs::create_dir_all(parent).await?;
                }
                if let Some(b64) = args.get("content_base64").and_then(|v| v.as_str()) {
                    let raw = data_encoding::BASE64
                        .decode(b64.as_bytes())
                        .map_err(|e| anyhow!("Invalid base64 payload: {}", e))?;
                    tokio::fs::write(&path, &raw).await?;
                    return Ok(json!({
                        "path": path.display().to_string(),
                        "bytes_written": raw.len(),
                        "encoding": "base64",
                        "status": "saved"
                    }));
                }
                let content = args
                    .get("content")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("Missing 'content' parameter"))?;
                tokio::fs::write(&path, content).await?;
                Ok(json!({
                    "path": path.display().to_string(),
                    "bytes_written": content.len(),
                    "encoding": "utf8",
                    "status": "saved"
                }))
            }
            other => Err(anyhow!("Unsupported fs tool: {}", other)),
        }
    }
}
