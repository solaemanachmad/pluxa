use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

pub struct ShellModule;

#[async_trait]
impl Module for ShellModule {
    fn name(&self) -> &'static str {
        "shell"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "run".to_string(),
                description: "Execute a command in the terminal on the target machine (PowerShell on Windows, sh on Linux/macOS).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "command": { "type": "string", "description": "Command line to execute" },
                        "cwd": { "type": "string", "description": "Optional working directory relative to workspace" }
                    },
                    "required": ["command"]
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
            "run" | "shell_exec" => {
                guard.ensure_shell_allowed()?;
                let cmd_str = args
                    .get("command")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("Missing 'command' argument"))?;

                let cwd = match args.get("cwd").and_then(|v| v.as_str()) {
                    Some(c) if !c.is_empty() => guard.resolve_path(c)?,
                    _ => guard.workspace.clone(),
                };

                let mut cmd = if cfg!(target_os = "windows") {
                    let mut c = Command::new("powershell");
                    c.args(["-NoProfile", "-NonInteractive", "-Command", cmd_str]);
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
                    tokio::time::timeout(Duration::from_secs(45), async {
                        tokio::try_join!(
                            child.wait(),
                            bounded_output(stdout),
                            bounded_output(stderr)
                        )
                    })
                    .await
                    .map_err(|_| anyhow!("Command timed out after 45 seconds"))??;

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
