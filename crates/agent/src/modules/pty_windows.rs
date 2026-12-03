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
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, WAIT_OBJECT_0},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::{
            CreateEventW, OpenEventW, OpenProcess, SetEvent, WaitForSingleObject,
            PROCESS_SYNCHRONIZE,
        },
    },
};

#[derive(Default)]
pub struct PtyModule {
    sessions: Arc<Mutex<HashMap<Uuid, Session>>>,
}

struct Session {
    master: Box<dyn MasterPty + Send>,
    input: mpsc::SyncSender<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
    job: Arc<OwnedHandle>,
    output: Arc<Mutex<Output>>,
    created: Instant,
}

#[derive(Default)]
struct Output {
    first: u64,
    data: VecDeque<u8>,
}

impl Output {
    fn append(&mut self, bytes: &[u8]) {
        let excess = (self.data.len() + bytes.len()).saturating_sub(256 * 1024);
        self.data.drain(..excess);
        self.first += excess as u64;
        self.data.extend(bytes);
    }

    fn read(&self, cursor: u64, closed: bool) -> Value {
        let start = cursor.clamp(self.first, self.first + self.data.len() as u64);
        let bytes: Vec<u8> = self
            .data
            .iter()
            .skip((start - self.first) as usize)
            .take(16 * 1024)
            .copied()
            .collect();
        json!({ "state": if closed { "closed" } else { "running" },
                "data_base64": BASE64.encode(&bytes), "next": start + bytes.len() as u64,
                "truncated": cursor < self.first })
    }
}

pub fn enabled() -> bool {
    std::env::var("PLUXA_ENABLE_PTY").as_deref() == Ok("1")
}

fn event_name(id: Uuid) -> Vec<u16> {
    format!("Local\\PluxaPty-{}", id.simple())
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

pub fn helper(id: &str) -> Result<i32> {
    ensure!(enabled(), "PTY is disabled");
    let id = Uuid::parse_str(id)?;
    let name = event_name(id);
    let event = unsafe { OpenEventW(0x00100000, 0, name.as_ptr()) };
    ensure!(!event.is_null(), "PTY readiness event unavailable");
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    let ready = unsafe { WaitForSingleObject(event.as_raw_handle(), 5000) };
    ensure!(
        ready == WAIT_OBJECT_0,
        "PTY process was not assigned to its job"
    );
    let shell = std::path::Path::new(
        &std::env::var_os("SystemRoot")
            .ok_or_else(|| anyhow!("Windows system root unavailable"))?,
    )
    .join("System32")
    .join("cmd.exe");
    let status = std::process::Command::new(shell)
        .args(["/D", "/Q"])
        .status()?;
    Ok(status.code().unwrap_or(1))
}

fn dimensions(args: &Value) -> PtySize {
    let size = |name: &str, default: u16, maximum: u16| {
        args.get(name)
            .and_then(Value::as_u64)
            .unwrap_or(default.into())
            .clamp(2, maximum.into()) as u16
    };
    PtySize {
        rows: size("rows", 24, 160),
        cols: size("cols", 80, 320),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn create_job() -> Result<OwnedHandle> {
    let raw = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_JOB_MEMORY;
    limits.BasicLimitInformation.ActiveProcessLimit = 64;
    limits.JobMemoryLimit = 512 * 1024 * 1024;
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(job)
}

fn stop_job(job: &OwnedHandle) -> Result<()> {
    let terminated = unsafe { TerminateJobObject(job.as_raw_handle(), 130) };
    if terminated == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    for _ in 0..40 {
        let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let ok = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                std::mem::size_of_val(&accounting) as u32,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        if accounting.ActiveProcesses == 0 {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    Err(anyhow!("Could not verify ConPTY process cleanup"))
}

fn open(id: Uuid, args: &Value, guard: &Guard) -> Result<Session> {
    let job = Arc::new(create_job()?);
    let name = event_name(id);
    let raw = unsafe { CreateEventW(ptr::null(), 1, 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let reused = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    ensure!(!reused, "PTY readiness event already exists");
    let pair = native_pty_system().openpty(dimensions(args))?;
    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let mut command = CommandBuilder::new(std::env::current_exe()?);
    command.env_remove("PLUXA_TOKEN");
    command.env_remove("DATABASE_URL");
    command.arg("--pluxa-pty-helper");
    command.arg(id.to_string());
    command.cwd(&guard.workspace);
    let mut child = pair.slave.spawn_command(command)?;
    drop(pair.slave);
    let setup = (|| -> Result<OwnedHandle> {
        let process = child
            .as_raw_handle()
            .ok_or_else(|| anyhow!("PTY process handle unavailable"))?;
        ensure!(
            unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } != 0,
            "Windows refused to assign the PTY helper to its Job Object"
        );
        let pid = child
            .process_id()
            .ok_or_else(|| anyhow!("PTY process ID unavailable"))?;
        let watcher = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        ensure!(!watcher.is_null(), "PTY process watcher unavailable");
        let watcher = unsafe { OwnedHandle::from_raw_handle(watcher) };
        ensure!(
            unsafe { SetEvent(event.as_raw_handle()) } != 0,
            "Could not release PTY helper"
        );
        Ok(watcher)
    })();
    let watcher = match setup {
        Ok(watcher) => watcher,
        Err(error) => {
            let _ = child.kill();
            return Err(error);
        }
    };
    let watched_job = job.clone();
    std::thread::spawn(move || {
        // Keep the readiness event alive until the helper has opened it or exited.
        let _event = event;
        unsafe { WaitForSingleObject(watcher.as_raw_handle(), 15 * 60 * 1000) };
        let _ = stop_job(&watched_job);
    });
    let output = Arc::new(Mutex::new(Output::default()));
    let captured = output.clone();
    std::thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(count) = reader.read(&mut chunk) {
            if count == 0 {
                break;
            }
            let Ok(mut target) = captured.lock() else {
                break;
            };
            target.append(&chunk[..count]);
        }
    });
    let (input, receive) = mpsc::sync_channel::<Vec<u8>>(4);
    std::thread::spawn(move || {
        while let Ok(bytes) = receive.recv() {
            if writer
                .write_all(&bytes)
                .and_then(|_| writer.flush())
                .is_err()
            {
                break;
            }
        }
    });
    Ok(Session {
        master: pair.master,
        input,
        child,
        job,
        output,
        created: Instant::now(),
    })
}

#[async_trait]
impl Module for PtyModule {
    fn name(&self) -> &'static str {
        "pty-conpty-v1"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "pty_session".into(),
            description: "Authenticated console ConPTY transport.".into(),
            input_schema: json!({ "type": "object" }),
            annotations: None,
        }]
    }

    async fn stop_sessions(&self) {
        let sessions = self.sessions.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let Ok(mut sessions) = sessions.lock() else {
                return;
            };
            let pending = std::mem::take(&mut *sessions);
            drop(sessions);
            std::thread::scope(|scope| {
                for (_, session) in pending {
                    scope.spawn(move || {
                        let _ = stop_job(&session.job);
                    });
                }
            });
        })
        .await;
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;
        ensure!(
            tool == "pty_session" && enabled(),
            "Supervised ConPTY is unavailable"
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
                    Ok(session
                        .output
                        .lock()
                        .map_err(|_| anyhow!("PTY output unavailable"))?
                        .read(cursor, ended))
                }
                "resize" if !ended => {
                    session.master.resize(dimensions(&args))?;
                    Ok(json!({ "state": "running" }))
                }
                "write" if !ended => {
                    let text = args
                        .get("text")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("PTY input is required"))?;
                    ensure!(text.len() <= 4096, "PTY input exceeds the buffer limit");
                    let accepted = if session.input.try_send(text.as_bytes().to_vec()).is_ok() {
                        text.len()
                    } else {
                        0
                    };
                    Ok(json!({ "state": "running", "accepted": accepted }))
                }
                "close" => {
                    stop_job(&session.job)?;
                    sessions.remove(&id);
                    Ok(json!({ "state": "closed" }))
                }
                _ => Err(anyhow!("PTY action is unavailable in the current state")),
            }
        })
        .await?
    }
}
