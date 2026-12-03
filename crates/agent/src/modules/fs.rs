use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;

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
        let raw_path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let path = guard.resolve_path(raw_path)?;

        let workspace = guard.workspace_dir.clone();
        let relative = if workspace.is_some() {
            let relative = path.strip_prefix(&guard.workspace)?;
            if relative.as_os_str().is_empty() {
                Path::new(".")
            } else {
                relative
            }
            .to_owned()
        } else {
            path.clone()
        };
        if matches!(tool, "write" | "fs_write") {
            guard.ensure_write_allowed()?;
        }
        let tool = tool.to_owned();
        tokio::task::spawn_blocking(move || {
            match tool.as_str() {
                "files" | "fs_list" => {
                    let entries = match &workspace {
                        Some(dir) => dir.read_dir(&relative)?.map(|entry| {
                            let entry = entry?;
                            let kind = entry.file_type()?;
                            let size = if kind.is_symlink() { 0 } else { entry.metadata().map(|m| m.len()).unwrap_or(0) };
                            Ok(file_entry(&entry.file_name(), kind.is_dir(), size))
                        }).collect::<Result<Vec<_>>>()?,
                        None => std::fs::read_dir(&path)?.map(|entry| {
                            let entry = entry?;
                            let meta = entry.metadata()?;
                            Ok(file_entry(&entry.file_name(), meta.is_dir(), meta.len()))
                        }).collect::<Result<Vec<_>>>()?,
                    };
                    Ok(json!({ "path": path.display().to_string(), "entries": entries }))
                }
                "read" | "fs_read" => {
                    const MAX_BYTES: usize = 25 * 1024 * 1024;
                    let file = match &workspace {
                        Some(dir) => open_restricted(dir, &relative, false)?,
                        None if std::fs::metadata(&path)?.is_file() => std::fs::File::open(&path)?,
                        _ => return Err(anyhow!("Only regular files can be transferred")),
                    };
                    anyhow::ensure!(file.metadata()?.is_file(), "Only regular files can be transferred");
                    let mut bytes = Vec::new();
                    file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
                    anyhow::ensure!(bytes.len() <= MAX_BYTES, "File exceeds 25 MB transfer limit");
                    let size = bytes.len();
                    let force_binary = args.get("binary").and_then(Value::as_bool).unwrap_or(false);
                    let content = if force_binary { Err(bytes) } else { String::from_utf8(bytes).map_err(|error| error.into_bytes()) };
                    Ok(match content {
                        Ok(text) => json!({ "path": path.display().to_string(), "size": size, "encoding": "utf8", "content": text }),
                        Err(bytes) => json!({ "path": path.display().to_string(), "size": size, "encoding": "base64", "content_base64": data_encoding::BASE64.encode(&bytes) }),
                    })
                }
                "write" | "fs_write" => {
                    let (content, encoding) = if let Some(encoded) = args.get("content_base64").and_then(Value::as_str) {
                        (data_encoding::BASE64.decode(encoded.as_bytes())?, "base64")
                    } else {
                        (args.get("content").and_then(Value::as_str).ok_or_else(|| anyhow!("Missing 'content' parameter"))?.as_bytes().to_vec(), "utf8")
                    };
                    let parent = relative.parent().filter(|parent| !parent.as_os_str().is_empty());
                    if let Some(dir) = &workspace {
                        if let Some(parent) = parent { dir.create_dir_all(parent)?; }
                        let mut file = open_restricted(dir, &relative, true)?;
                        file.set_len(0)?;
                        file.write_all(&content)?;
                    } else {
                        if let Some(parent) = parent { std::fs::create_dir_all(parent)?; }
                        std::fs::write(&path, &content)?;
                    }
                    Ok(json!({ "path": path.display().to_string(), "bytes_written": content.len(), "encoding": encoding, "status": "saved" }))
                }
                other => Err(anyhow!("Unsupported fs tool: {}", other)),
            }
        }).await?
    }
}

fn open_restricted(dir: &cap_std::fs::Dir, path: &Path, write: bool) -> Result<std::fs::File> {
    match dir.metadata(path) {
        Ok(metadata) => anyhow::ensure!(metadata.is_file(), "Only regular files are allowed"),
        Err(error) if write && error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }

    let mut options = cap_std::fs::OpenOptions::new();
    options.read(!write).write(write).create(write);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = dir.open_with(path, &options)?.into_std();
    let metadata = file.metadata()?;
    anyhow::ensure!(metadata.is_file(), "Only regular files are allowed");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        anyhow::ensure!(metadata.nlink() == 1, "Hard-linked files are not allowed");
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };

        let mut information = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // The handle stays open until after the call and the OS initializes the buffer on success.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), information.as_mut_ptr()) }
            == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        anyhow::ensure!(
            unsafe { information.assume_init() }.nNumberOfLinks == 1,
            "Hard-linked files are not allowed"
        );
    }
    Ok(file)
}

fn file_entry(name: &std::ffi::OsStr, directory: bool, size: u64) -> Value {
    json!({
        "name": name.to_string_lossy(),
        "type": if directory { "dir" } else { "file" },
        "size": size
    })
}
