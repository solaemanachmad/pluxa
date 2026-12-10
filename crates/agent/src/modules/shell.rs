use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

pub struct ShellModule;

const MAX_DOWNLOAD_BYTES: u64 = 250 * 1024 * 1024; // 250 MB

#[async_trait]
impl Module for ShellModule {
    fn name(&self) -> &'static str {
        "shell"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "run".to_string(),
                description: "Execute a command in the terminal on the target machine (PowerShell with TLS 1.2 on Windows, sh on Linux/macOS).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "command": { "type": "string", "description": "Command line to execute" },
                        "cwd": { "type": "string", "description": "Optional working directory relative to workspace" },
                        "timeout": { "type": "integer", "minimum": 5, "maximum": 300, "description": "Optional timeout in seconds (default 60, max 300)" }
                    },
                    "required": ["command"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "download".to_string(),
                description: "Download a file directly over HTTP/HTTPS to the target machine using native Rust TLS (reliable on Windows, supports redirects and large files up to 250 MB).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "url": { "type": "string", "description": "HTTP or HTTPS URL to download" },
                        "path": { "type": "string", "description": "Optional destination path (relative to workspace, or absolute in full mode). Defaults to filename in workspace." },
                        "headers": { "type": "object", "description": "Optional HTTP headers (e.g. Authorization, Cookie)" },
                        "timeout": { "type": "integer", "minimum": 5, "maximum": 300, "description": "Optional timeout in seconds (default 120, max 300)" }
                    },
                    "required": ["url"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "info".to_string(),
                description: "Inspect system environment, OS details, workspace path, and access mode of the target machine.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" }
                    }
                }),
                annotations: None,
            },
        ]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        match tool {
            "info" | "sys_info" => Ok(json!({
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "mode": guard.mode.as_str(),
                "workspace": guard.workspace.display().to_string(),
                "current_dir": std::env::current_dir().ok().map(|p| p.display().to_string()),
            })),
            "download" => download_file(&args, guard).await,
            "run" | "shell_exec" => {
                guard.ensure_shell_allowed()?;
                let cmd_str = args
                    .get("command")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("Missing 'command' argument"))?;

                let timeout_secs = args
                    .get("timeout")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(60)
                    .clamp(5, 300);

                let cwd = match args.get("cwd").and_then(|v| v.as_str()) {
                    Some(c) if !c.is_empty() => guard.resolve_path(c)?,
                    _ => guard.workspace.clone(),
                };

                let mut cmd = if cfg!(target_os = "windows") {
                    let wrapped = format!(
                        "$ProgressPreference = 'SilentlyContinue'; try {{ [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13 }} catch {{ [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 }}; {cmd_str}"
                    );
                    let mut c = Command::new("powershell");
                    c.args(["-NoProfile", "-NonInteractive", "-Command", &wrapped]);
                    c
                } else {
                    let mut c = Command::new("sh");
                    c.args(["-c", cmd_str]);
                    c
                };

                cmd.current_dir(&cwd)
                    .kill_on_drop(true)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());

                let mut child = cmd.spawn()?;
                let stdout = child
                    .stdout
                    .take()
                    .ok_or_else(|| anyhow!("Missing stdout pipe"))?;
                let stderr = child
                    .stderr
                    .take()
                    .ok_or_else(|| anyhow!("Missing stderr pipe"))?;
                let (status, (stdout, stdout_truncated), (stderr, stderr_truncated)) =
                    tokio::time::timeout(Duration::from_secs(timeout_secs), async {
                        tokio::try_join!(
                            child.wait(),
                            bounded_output(stdout),
                            bounded_output(stderr)
                        )
                    })
                    .await
                    .map_err(|_| anyhow!("Command timed out after {} seconds", timeout_secs))??;

                Ok(json!({
                    "exit_code": status.code().unwrap_or(-1),
                    "cwd": cwd.display().to_string(),
                    "stdout": String::from_utf8_lossy(&stdout),
                    "stderr": String::from_utf8_lossy(&stderr),
                    "stdout_truncated": stdout_truncated,
                    "stderr_truncated": stderr_truncated,
                }))
            }
            other => Err(anyhow!("Unsupported shell tool: {}", other)),
        }
    }
}

fn infer_filename_from_url(url: &str) -> String {
    let trimmed = url.split(['?', '#']).next().unwrap_or(url);
    let raw = trimmed.rsplit('/').next().unwrap_or("").trim();
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(120)
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "download.bin".to_string()
    } else {
        cleaned
    }
}

async fn download_file(args: &Value, guard: &Guard) -> Result<Value> {
    guard.ensure_write_allowed()?;
    let raw_url = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("Missing 'url' argument"))?;
    ensure!(
        raw_url.starts_with("http://") || raw_url.starts_with("https://"),
        "Only http:// and https:// URLs are supported"
    );

    let timeout_secs = args
        .get("timeout")
        .and_then(Value::as_u64)
        .unwrap_or(120)
        .clamp(5, 300);

    let dest: PathBuf = match args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => guard.resolve_path(p)?,
        None => guard.resolve_path(&infer_filename_from_url(raw_url))?,
    };

    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await?;
        }
    }

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Pluxa-Agent/0.2")
        .build()?;

    let mut req = client.get(raw_url);
    if let Some(hdrs) = args.get("headers").and_then(Value::as_object) {
        for (k, v) in hdrs {
            if let Some(val) = v.as_str() {
                req = req.header(k.as_str(), val);
            }
        }
    }

    let mut resp = req.send().await?;
    let status = resp.status();
    ensure!(
        status.is_success(),
        "Download failed with HTTP {} for {}",
        status,
        raw_url
    );

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    let mut file = tokio::fs::File::create(&dest).await?;
    let mut total: u64 = 0;
    let mut hasher = Sha256::new();

    while let Some(bytes) = resp.chunk().await? {
        total += bytes.len() as u64;
        if total > MAX_DOWNLOAD_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&dest).await;
            return Err(anyhow!(
                "Download exceeded {} MB limit",
                MAX_DOWNLOAD_BYTES / (1024 * 1024)
            ));
        }
        hasher.update(&bytes);
        file.write_all(&bytes).await?;
    }
    file.flush().await?;

    let sha256 = format!("{:x}", hasher.finalize());
    Ok(json!({
        "ok": true,
        "url": raw_url,
        "path": dest.display().to_string(),
        "bytes": total,
        "status": status.as_u16(),
        "content_type": content_type,
        "sha256": sha256,
    }))
}

async fn bounded_output(mut reader: impl AsyncRead + Unpin) -> std::io::Result<(Vec<u8>, bool)> {
    const LIMIT: usize = 256 * 1024;
    let mut output = Vec::new();
    let mut chunk = [0; 8192];
    let mut truncated = false;
    loop {
        let read = reader.read(&mut chunk).await?;
        if read == 0 {
            return Ok((output, truncated));
        }
        let retained = read.min(LIMIT - output.len());
        output.extend_from_slice(&chunk[..retained]);
        truncated |= retained < read;
    }
}

#[cfg(test)]
mod tests {
    use super::infer_filename_from_url;

    #[test]
    fn infers_safe_download_filename() {
        assert_eq!(
            infer_filename_from_url("https://example.com/files/paper_2026.pdf?token=abc"),
            "paper_2026.pdf"
        );
        assert_eq!(
            infer_filename_from_url("https://example.com/"),
            "download.bin"
        );
    }
}
