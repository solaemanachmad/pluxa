use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};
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
                        "content": { "type": "string", "description": "Full text content to write" },
                        "sha256": { "type": "string", "pattern": "^[a-f0-9]{64}$", "description": "Verify transferred bytes against this SHA-256 digest" }
                    },
                    "required": ["path", "content"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "rename".to_string(),
                description: "Rename or move a file or folder on the target machine (requires workspace or full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "path": { "type": "string", "description": "Existing file or folder path" },
                        "new_path": { "type": "string", "description": "New file or folder path" }
                    },
                    "required": ["path", "new_path"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "mkdir".to_string(),
                description: "Create a new directory (and missing parents) on the target machine (requires workspace or full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "path": { "type": "string", "description": "Directory path to create" }
                    },
                    "required": ["path"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "delete".to_string(),
                description: "Delete a file or directory on the target machine (requires workspace or full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "path": { "type": "string", "description": "File or directory path to delete" },
                        "recursive": { "type": "boolean", "description": "Required when deleting a non-empty directory" }
                    },
                    "required": ["path"]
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
        if matches!(tool, "write" | "fs_write" | "rename" | "mkdir" | "delete") {
            guard.ensure_write_allowed()?;
        }
        let new_target = if tool == "rename" {
            let raw_new = args
                .get("new_path")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Missing 'new_path' parameter"))?;
            let resolved_new = guard.resolve_path(raw_new)?;
            let rel_new = if workspace.is_some() {
                let rel = resolved_new.strip_prefix(&guard.workspace)?;
                if rel.as_os_str().is_empty() {
                    return Err(anyhow!("Destination cannot be workspace root"));
                }
                rel.to_owned()
            } else {
                resolved_new.clone()
            };
            Some((resolved_new, rel_new))
        } else {
            None
        };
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
                    const MAX_CHUNK: usize = 1024 * 1024;
                    let mut file = match &workspace {
                        Some(dir) => open_restricted(dir, &relative, false)?,
                        None if std::fs::metadata(&path)?.is_file() => std::fs::File::open(&path)?,
                        _ => return Err(anyhow!("Only regular files can be transferred")),
                    };
                    let meta = file.metadata()?;
                    anyhow::ensure!(meta.is_file(), "Only regular files can be transferred");
                    let total = meta.len();
                    anyhow::ensure!(total <= MAX_BYTES as u64, "File exceeds 25 MB transfer limit");

                    let offset = args.get("offset").and_then(Value::as_u64);
                    let length = args.get("length").and_then(Value::as_u64);
                    if offset.is_some() || length.is_some() {
                        let start = offset.unwrap_or(0);
                        anyhow::ensure!(start <= total, "Offset exceeds file size");
                        let take = length.unwrap_or(MAX_CHUNK as u64).min(MAX_CHUNK as u64);
                        anyhow::ensure!(take > 0, "Chunk length must be positive");
                        file.seek(SeekFrom::Start(start))?;
                        let mut bytes = Vec::with_capacity(take.min(total - start) as usize);
                        file.take(take).read_to_end(&mut bytes)?;
                        let end = start + bytes.len() as u64;
                        return Ok(json!({
                            "path": path.display().to_string(),
                            "size": bytes.len(),
                            "total": total,
                            "offset": start,
                            "eof": end >= total,
                            "encoding": "base64",
                            "content_base64": data_encoding::BASE64.encode(&bytes)
                        }));
                    }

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
                    if let Some(expected) = args.get("sha256") {
                        let expected = expected.as_str().ok_or_else(|| anyhow!("Invalid SHA-256"))?;
                        let actual = format!("{:x}", Sha256::digest(&content));
                        anyhow::ensure!(actual == expected, "Transfer integrity check failed");
                        let atomic = verified_transfer(workspace.as_deref(), &relative, &content)?;
                        return Ok(json!({
                            "path": path.display().to_string(), "bytes_written": content.len(),
                            "encoding": encoding, "status": "saved", "sha256": actual, "atomic": atomic
                        }));
                    }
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
                "rename" => {
                    let (new_path, new_relative) =
                        new_target.ok_or_else(|| anyhow!("Missing 'new_path' parameter"))?;
                    if let Some(dir) = &workspace {
                        anyhow::ensure!(!dir.exists(&new_relative), "Destination already exists");
                        if let Some(parent) = new_relative.parent().filter(|p| !p.as_os_str().is_empty()) {
                            dir.create_dir_all(parent)?;
                        }
                        dir.rename(&relative, dir, &new_relative)?;
                    } else {
                        anyhow::ensure!(!new_path.exists(), "Destination already exists");
                        if let Some(parent) = new_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                            std::fs::create_dir_all(parent)?;
                        }
                        std::fs::rename(&path, &new_path)?;
                    }
                    Ok(json!({
                        "from": path.display().to_string(),
                        "to": new_path.display().to_string(),
                        "status": "renamed"
                    }))
                }
                "mkdir" => {
                    anyhow::ensure!(
                        relative != Path::new(".") && !relative.as_os_str().is_empty(),
                        "Directory path cannot be workspace root"
                    );
                    if let Some(dir) = &workspace {
                        dir.create_dir_all(&relative)?;
                    } else {
                        std::fs::create_dir_all(&path)?;
                    }
                    Ok(json!({
                        "path": path.display().to_string(),
                        "status": "created"
                    }))
                }
                "delete" => {
                    let recursive = args.get("recursive").and_then(Value::as_bool).unwrap_or(false);
                    anyhow::ensure!(
                        relative != Path::new(".") && !relative.as_os_str().is_empty(),
                        "Cannot delete workspace root"
                    );
                    if let Some(dir) = &workspace {
                        let meta = dir.symlink_metadata(&relative)?;
                        if meta.is_dir() {
                            if recursive {
                                dir.remove_dir_all(&relative)?;
                            } else {
                                dir.remove_dir(&relative)?;
                            }
                        } else {
                            dir.remove_file(&relative)?;
                        }
                    } else {
                        anyhow::ensure!(
                            path.parent().is_some(),
                            "Refusing to delete filesystem root"
                        );
                        let meta = std::fs::symlink_metadata(&path)?;
                        if meta.is_dir() {
                            if recursive {
                                std::fs::remove_dir_all(&path)?;
                            } else {
                                std::fs::remove_dir(&path)?;
                            }
                        } else {
                            std::fs::remove_file(&path)?;
                        }
                    }
                    Ok(json!({
                        "path": path.display().to_string(),
                        "status": "deleted"
                    }))
                }
                other => Err(anyhow!("Unsupported fs tool: {}", other)),
            }
        }).await?
    }
}

fn publish_transfer(
    dir: Option<&cap_std::fs::Dir>,
    temporary: &Path,
    path: &Path,
) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        match dir {
            Some(dir) => {
                dir.hard_link(temporary, dir, path)?;
                dir.remove_file(temporary)
            }
            None => {
                std::fs::hard_link(temporary, path)?;
                std::fs::remove_file(temporary)
            }
        }
    }
    #[cfg(not(windows))]
    match dir {
        Some(dir) => dir.rename(temporary, dir, path),
        None => std::fs::rename(temporary, path),
    }
}

fn verified_transfer(dir: Option<&cap_std::fs::Dir>, path: &Path, bytes: &[u8]) -> Result<bool> {
    anyhow::ensure!(path.file_name().is_some(), "Transfer requires a file path");
    let parent = path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let temporary = parent.join(format!(".pluxa-{}.part", uuid::Uuid::new_v4()));
    let metadata = match dir {
        Some(dir) => dir
            .symlink_metadata(path)
            .map(|metadata| metadata.is_file()),
        None => std::fs::symlink_metadata(path).map(|metadata| metadata.is_file()),
    };
    if let Ok(regular) = metadata.as_ref() {
        anyhow::ensure!(*regular, "Transfer destination must be a regular file");
        let existing = match dir {
            Some(dir) => open_restricted(dir, path, true)?,
            None => std::fs::OpenOptions::new().write(true).open(path)?,
        };
        #[cfg(windows)]
        {
            let mut existing = existing;
            // Replacing the file could drop an existing destination's Windows ACL.
            existing.set_len(0)?;
            existing.write_all(bytes)?;
            existing.sync_all()?;
            return Ok(false);
        }
        #[cfg(not(windows))]
        drop(existing);
    } else if let Err(error) = metadata {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(error.into());
        }
    }
    let mut cap_options = cap_std::fs::OpenOptions::new();
    cap_options.write(true).create_new(true);
    let mut std_options = std::fs::OpenOptions::new();
    std_options.write(true).create_new(true);
    #[cfg(unix)]
    {
        cap_std::fs::OpenOptionsExt::mode(&mut cap_options, 0o600);
        std::os::unix::fs::OpenOptionsExt::mode(&mut std_options, 0o600);
    }
    let mut file = match dir {
        Some(dir) => {
            dir.create_dir_all(parent)?;
            dir.open_with(&temporary, &cap_options)?.into_std()
        }
        None => {
            std::fs::create_dir_all(parent)?;
            std_options.open(&temporary)?
        }
    };
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let finalized = written.and_then(|_| publish_transfer(dir, &temporary, path));
    if let Err(error) = finalized {
        let _ = match dir {
            Some(dir) => dir.remove_file(&temporary),
            None => std::fs::remove_file(&temporary),
        };
        return Err(error.into());
    }
    Ok(true)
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

#[cfg(test)]
mod tests {
    use super::*;
    use proto::AccessMode;

    #[tokio::test]
    async fn mkdir_and_delete_respect_workspace_and_readonly() {
        let root = std::env::temp_dir().join(format!("pluxa-fs-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();

        let ws_guard = Guard::new(AccessMode::Workspace, root.clone()).unwrap();
        let ro_guard = Guard::new(AccessMode::Readonly, root.clone()).unwrap();

        // Readonly rejects mkdir and delete
        assert!(FsModule
            .execute("mkdir", json!({ "path": "blocked" }), &ro_guard)
            .await
            .is_err());

        // Workspace creates nested folder & file
        FsModule
            .execute("mkdir", json!({ "path": "notes/sub" }), &ws_guard)
            .await
            .unwrap();
        assert!(root.join("notes/sub").is_dir());

        FsModule
            .execute(
                "write",
                json!({ "path": "notes/sub/hello.txt", "content": "hi" }),
                &ws_guard,
            )
            .await
            .unwrap();
        assert!(root.join("notes/sub/hello.txt").is_file());

        // Refuses deleting workspace root
        assert!(FsModule
            .execute("delete", json!({ "path": ".", "recursive": true }), &ws_guard)
            .await
            .is_err());

        // Refuses non-recursive delete of non-empty dir
        assert!(FsModule
            .execute("delete", json!({ "path": "notes", "recursive": false }), &ws_guard)
            .await
            .is_err());

        // Deletes single file
        FsModule
            .execute("delete", json!({ "path": "notes/sub/hello.txt" }), &ws_guard)
            .await
            .unwrap();
        assert!(!root.join("notes/sub/hello.txt").exists());

        // Recursive delete removes folder tree
        FsModule
            .execute("delete", json!({ "path": "notes", "recursive": true }), &ws_guard)
            .await
            .unwrap();
        assert!(!root.join("notes").exists());

        let _ = std::fs::remove_dir_all(&root);
    }
}
