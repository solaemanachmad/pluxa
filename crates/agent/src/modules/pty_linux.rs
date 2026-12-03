use crate::{guard::Guard, modules::Module};
use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use data_encoding::BASE64;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use proto::ToolSpec;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    io::{Read, Write},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

const OUTPUT_LIMIT: usize = 256 * 1024;
const READ_LIMIT: usize = 16 * 1024;

#[derive(Default)]
pub struct PtyModule {
    sessions: Arc<Mutex<HashMap<Uuid, Session>>>,
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    output: Arc<Mutex<Output>>,
    created: Instant,
}

#[derive(Default)]
struct Output {
    start: u64,
    data: VecDeque<u8>,
}

impl Output {
    fn extend(&mut self, data: &[u8]) {
        let overflow = (self.data.len() + data.len()).saturating_sub(OUTPUT_LIMIT);
        self.start += overflow as u64;
        self.data.drain(..overflow);
        self.data.extend(data);
    }

    fn read(&self, cursor: u64) -> Value {
        let end = self.start + self.data.len() as u64;
        let position = cursor.clamp(self.start, end);
        let bytes: Vec<u8> = self
            .data
            .iter()
            .skip((position - self.start) as usize)
            .take(READ_LIMIT)
            .copied()
            .collect();
        json!({ "data_base64": BASE64.encode(&bytes), "next": position + bytes.len() as u64,
                "truncated": cursor < self.start })
    }
}

pub fn enabled() -> bool {
    std::env::var("PLUXA_ENABLE_PTY").as_deref() == Ok("1")
        && std::path::Path::new("/sys/fs/cgroup/cgroup.controllers").is_file()
}

fn dimensions(args: &Value) -> PtySize {
    let dimension = |key: &str, fallback: u16, max: u16| {
        args.get(key)
            .and_then(Value::as_u64)
            .unwrap_or(fallback.into())
            .clamp(2, max.into()) as u16
    };
    PtySize {
        rows: dimension("rows", 24, 160),
        cols: dimension("cols", 80, 320),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn unit_name(id: Uuid) -> String {
    format!("pluxa-pty-{}.service", id.simple())
}

fn systemctl_with_timeout(timeout: &str, args: &[&str]) -> Result<std::process::Output> {
    Ok(Command::new("timeout")
        .args([timeout, "systemctl", "--user", "--no-ask-password"])
        .args(args)
        .stdin(Stdio::null())
        .output()?)
}

fn systemctl(args: &[&str]) -> Result<std::process::Output> {
    systemctl_with_timeout("7s", args)
}

fn open(id: Uuid, args: &Value, guard: &Guard) -> Result<Session> {
    ensure!(
        systemctl(&["is-system-running"])?.status.success(),
        "The local systemd user manager is unavailable"
    );
    let pair = native_pty_system().openpty(dimensions(args))?;
    let unit = unit_name(id);
    let mut command = CommandBuilder::new("systemd-run");
    command.args([
        "--user",
        "--no-ask-password",
        "--quiet",
        "--wait",
        "--collect",
        "--pty",
        "--service-type=exec",
        "--property=KillMode=control-group",
        "--property=TimeoutStopSec=2s",
        "--property=RuntimeMaxSec=15min",
        "--property=MemoryMax=512M",
        "--property=TasksMax=64",
        "--property=NoNewPrivileges=yes",
        "--setenv=TERM=xterm-256color",
    ]);
    command.arg(format!("--unit={unit}"));
    let cwd = guard
        .workspace
        .to_str()
        .ok_or_else(|| anyhow!("Workspace path must be UTF-8"))?;
    command.arg(format!("--working-directory={cwd}"));
    command.args(["--", "/bin/sh", "-i"]);
    let mut reader = pair.master.try_clone_reader()?;
    let writer = pair.master.take_writer()?;
    let fd = pair
        .master
        .as_raw_fd()
        .ok_or_else(|| anyhow!("PTY file descriptor is unavailable"))?;
    // The duplicated handles share this file status flag. Neither a reader nor writer can stall the agent.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    ensure!(
        flags >= 0 && unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == 0,
        "Could not make the PTY nonblocking"
    );

    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let mut active = false;
    for _ in 0..6 {
        if child.try_wait()?.is_some() {
            break;
        }
        if let Ok(state) =
            systemctl_with_timeout("1s", &["show", "--property=ActiveState", "--value", &unit])
        {
            if state.stdout == b"active\n" {
                active = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if !active {
        let _ = systemctl(&["--no-block", "stop", &unit]);
        let _ = child.kill();
        let _ = child.wait();
        return Err(anyhow!("Could not start a supervised terminal cgroup"));
    }
    let output = Arc::new(Mutex::new(Output::default()));
    let captured = output.clone();
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let Ok(mut output) = captured.lock() else {
                        break;
                    };
                    output.extend(&buffer[..count]);
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => break,
            }
        }
    });
    Ok(Session {
        master: pair.master,
        writer,
        child,
        output,
        created: Instant::now(),
    })
}

#[async_trait]
impl Module for PtyModule {
    fn name(&self) -> &'static str {
        "pty-systemd-v1"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "pty_session".into(),
            description: "Authenticated console PTY transport.".into(),
            input_schema: json!({ "type": "object" }),
            annotations: None,
        }]
    }

    async fn stop_sessions(&self) {
        let sessions = self.sessions.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(mut sessions) = sessions.lock() else { return; };
            let pending = std::mem::take(&mut *sessions);
            drop(sessions);
            std::thread::scope(|scope| {
                for (id, mut session) in pending {
                    scope.spawn(move || {
                        let unit = unit_name(id);
                        if !matches!(systemctl(&["stop", &unit]), Ok(result) if result.status.success()) {
                            let _ = session.child.kill();
                        }
                    });
                }
            });
        }).await;
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;
        ensure!(
            tool == "pty_session" && enabled(),
            "Supervised PTY is unavailable"
        );
        let id = Uuid::parse_str(args.get("id").and_then(Value::as_str).unwrap_or_default())?;
        let sessions = self.sessions.clone();
        let guard = guard.clone();
        tokio::task::spawn_blocking(move || -> Result<Value> {
            let mut sessions = sessions
                .lock()
                .map_err(|_| anyhow!("PTY session store unavailable"))?;
            sessions.retain(|_, session| session.created.elapsed() < Duration::from_secs(1800));
            let action = args
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if action == "open" {
                ensure!(
                    sessions.len() < 8 && !sessions.contains_key(&id),
                    "PTY device session limit reached"
                );
                sessions.insert(id, open(id, &args, &guard)?);
                return Ok(json!({ "state": "running" }));
            }
            let session = sessions
                .get_mut(&id)
                .ok_or_else(|| anyhow!("Unknown PTY session"))?;
            let ended = session.child.try_wait()?.is_some();
            match action {
                "read" => {
                    let cursor = args
                        .get("cursor")
                        .and_then(Value::as_u64)
                        .unwrap_or_default();
                    let mut result = session
                        .output
                        .lock()
                        .map_err(|_| anyhow!("PTY output unavailable"))?
                        .read(cursor);
                    result["state"] = json!(if ended { "closed" } else { "running" });
                    Ok(result)
                }
                "resize" if !ended => {
                    session.master.resize(dimensions(&args))?;
                    Ok(json!({ "state": "running" }))
                }
                "write" if !ended => {
                    let input = args
                        .get("text")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("PTY input is required"))?;
                    ensure!(input.len() <= 4096, "PTY input exceeds the buffer limit");
                    let count = match session.writer.write(input.as_bytes()) {
                        Ok(count) => count,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => 0,
                        Err(error) => return Err(error.into()),
                    };
                    Ok(json!({ "state": "running", "accepted": count }))
                }
                "close" => {
                    if !ended {
                        let unit = unit_name(id);
                        ensure!(
                            systemctl(&["stop", &unit])?.status.success(),
                            "Could not verify PTY process cleanup"
                        );
                    }
                    sessions.remove(&id);
                    Ok(json!({ "state": "closed" }))
                }
                _ => Err(anyhow!("PTY action is unavailable in the current state")),
            }
        })
        .await?
    }
}
