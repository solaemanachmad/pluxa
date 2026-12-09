use crate::guard::Guard;
use crate::modules::{input, Module};
use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use data_encoding::BASE64;
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, ImageFormat};
use proto::ToolSpec;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use uuid::Uuid;
use xcap::{Monitor, Window};

pub struct DesktopModule;

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[async_trait]
impl Module for DesktopModule {
    fn name(&self) -> &'static str {
        "desktop"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "desktop_windows".into(),
                description: "List visible top-level windows on macOS.".into(),
                input_schema: json!({ "type": "object", "properties": { "device": { "type": "string" } } }),
                annotations: None,
            },
            ToolSpec {
                name: "desktop_focus".into(),
                description: "Focus an application window by window_id on macOS (requires full mode).".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "window_id": { "type": "string" }
                    },
                    "required": ["window_id"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "screen".into(),
                description: "Capture a compressed JPEG screenshot of the primary macOS display or a selected window.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "window_id": { "type": "string" },
                        "width": { "type": "integer", "minimum": 64, "maximum": 2048 }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "click".into(),
                description: "Move mouse to (x, y) and click (requires full mode).".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "x": { "type": "integer" },
                        "y": { "type": "integer" },
                        "button": { "type": "string", "enum": ["left", "right", "double"] }
                    },
                    "required": ["x", "y"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "type".into(),
                description: "Type text or press a keyboard shortcut (requires full mode).".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "text": { "type": "string" },
                        "key": { "type": "string" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "scroll".into(),
                description: "Scroll the mouse wheel up or down (requires full mode).".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "delta": { "type": "integer" },
                        "x": { "type": "integer" },
                        "y": { "type": "integer" }
                    },
                    "required": ["delta"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "open".into(),
                description: "Launch an application, file, or URL on macOS (requires full mode).".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "target": { "type": "string" }
                    },
                    "required": ["target"]
                }),
                annotations: None,
            },
        ]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;
        let tool = tool.to_owned();
        tokio::task::spawn_blocking(move || match tool.as_str() {
            "desktop_windows" => list_windows(),
            "desktop_focus" => focus_window(&args),
            "screen" => capture(&args),
            "click" | "type" | "scroll" => input::dispatch(&tool, &args).map_err(|err| {
                anyhow!(
                    "{err}. On macOS, grant Accessibility permission in System Settings -> Privacy & Security -> Accessibility."
                )
            }),
            "open" => open_target(&args),
            _ => Err(anyhow!("Unsupported macOS desktop tool: {tool}")),
        })
        .await?
    }
}

fn list_windows() -> Result<Value> {
    let windows = Window::all().map_err(|e| anyhow!("Could not list windows: {e}"))?;
    let items: Vec<Value> = windows
        .into_iter()
        .filter(|w| !w.is_minimized().unwrap_or(false))
        .filter_map(|w| {
            Some(json!({
                "window_id": w.id().ok()?.to_string(),
                "process_id": w.pid().ok()?,
                "title": w.title().unwrap_or_default(),
                "app": w.app_name().unwrap_or_default(),
                "x": w.x().unwrap_or_default(),
                "y": w.y().unwrap_or_default(),
                "width": w.width().unwrap_or_default(),
                "height": w.height().unwrap_or_default(),
            }))
        })
        .collect();
    Ok(json!({ "windows": items }))
}

fn focus_window(args: &Value) -> Result<Value> {
    let wid_str = args
        .get("window_id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing 'window_id'"))?;
    let wid: u32 = wid_str.parse().map_err(|_| anyhow!("Invalid window_id"))?;
    let win = Window::all()
        .map_err(|e| anyhow!("Could not list windows: {e}"))?
        .into_iter()
        .find(|w| w.id().ok() == Some(wid))
        .ok_or_else(|| anyhow!("Window not found"))?;
    let pid = win
        .pid()
        .map_err(|e| anyhow!("Could not resolve window PID: {e}"))?;
    let script = format!(
        "tell application \"System Events\" to set frontmost of first process whose unix id is {pid} to true"
    );
    let output = Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|e| anyhow!("Failed to invoke osascript: {e}"))?;
    ensure!(
        output.status.success(),
        "Could not focus window ({}). Grant Automation / Accessibility permission in System Settings -> Privacy & Security.",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(json!({
        "ok": true,
        "window_id": wid.to_string(),
        "process_id": pid,
        "title": win.title().unwrap_or_default(),
    }))
}

fn primary_monitor_logical_size() -> Option<(u32, u32)> {
    let monitors = Monitor::all().ok()?;
    let monitor = monitors
        .iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .or_else(|| monitors.first())?;
    let w = monitor.width().ok()?;
    let h = monitor.height().ok()?;
    if w > 0 && h > 0 {
        Some((w, h))
    } else {
        None
    }
}

fn capture_via_screencapture(window_id: Option<u32>) -> Result<DynamicImage> {
    let tmp = TempFileGuard(
        std::env::temp_dir().join(format!("pluxa-macos-screen-{}.jpg", Uuid::new_v4())),
    );
    let mut cmd = Command::new("/usr/sbin/screencapture");
    cmd.args(["-x", "-t", "jpg"]);
    if let Some(wid) = window_id {
        cmd.arg("-l").arg(wid.to_string());
    } else {
        cmd.arg("-m");
    }
    cmd.arg(&tmp.0);

    let output = cmd
        .output()
        .map_err(|e| anyhow!("Failed to launch /usr/sbin/screencapture: {e}"))?;
    ensure!(
        output.status.success(),
        "screencapture exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let bytes = std::fs::read(&tmp.0)
        .map_err(|e| anyhow!("screencapture produced no output image ({e})"))?;
    ensure!(
        !bytes.is_empty(),
        "screencapture produced an empty image"
    );
    let img = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg)
        .map_err(|e| anyhow!("Failed to decode screencapture JPEG: {e}"))?;
    ensure!(
        img.width() > 0 && img.height() > 0,
        "screencapture produced a zero-sized image"
    );
    Ok(img)
}

fn capture_frame(window_id: Option<u32>) -> Result<(DynamicImage, Option<(u32, u32)>, &'static str)> {
    if let Some(wid) = window_id {
        let mut logical_size = None;
        let xcap_attempt: Result<DynamicImage> = (|| {
            let win = Window::all()
                .map_err(|e| anyhow!("Could not list windows: {e}"))?
                .into_iter()
                .find(|w| w.id().ok() == Some(wid))
                .ok_or_else(|| anyhow!("Window not found"))?;
            if let (Ok(w), Ok(h)) = (win.width(), win.height()) {
                if w > 0 && h > 0 {
                    logical_size = Some((w, h));
                }
            }
            let raw = win
                .capture_image()
                .map_err(|e| anyhow!("Window capture failed: {e}"))?;
            ensure!(raw.width() > 0 && raw.height() > 0, "Window capture returned empty frame");
            Ok(DynamicImage::ImageRgba8(raw))
        })();

        return match xcap_attempt {
            Ok(img) => Ok((img, logical_size, "xcap")),
            Err(xcap_err) => match capture_via_screencapture(Some(wid)) {
                Ok(img) => Ok((img, logical_size, "screencapture")),
                Err(cli_err) => Err(anyhow!(
                    "macOS window capture failed (xcap: {xcap_err}; screencapture: {cli_err}). Grant Screen Recording permission in System Settings -> Privacy & Security -> Screen Recording."
                )),
            },
        };
    }

    let mut logical_size = primary_monitor_logical_size();
    let xcap_attempt: Result<DynamicImage> = (|| {
        let monitors = Monitor::all().map_err(|e| anyhow!("Monitor enumeration failed: {e}"))?;
        let monitor = monitors
            .into_iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .or_else(|| Monitor::all().ok()?.into_iter().next())
            .ok_or_else(|| anyhow!("No primary display found"))?;
        if logical_size.is_none() {
            if let (Ok(w), Ok(h)) = (monitor.width(), monitor.height()) {
                if w > 0 && h > 0 {
                    logical_size = Some((w, h));
                }
            }
        }
        let raw = monitor
            .capture_image()
            .map_err(|e| anyhow!("Display capture failed: {e}"))?;
        ensure!(raw.width() > 0 && raw.height() > 0, "Display capture returned empty frame");
        if logical_size.is_none() {
            if let Ok(scale) = monitor.scale_factor() {
                if scale > 1.0 {
                    logical_size = Some((
                        ((raw.width() as f32) / scale).round().max(1.0) as u32,
                        ((raw.height() as f32) / scale).round().max(1.0) as u32,
                    ));
                }
            }
        }
        Ok(DynamicImage::ImageRgba8(raw))
    })();

    match xcap_attempt {
        Ok(img) => Ok((img, logical_size, "xcap")),
        Err(xcap_err) => match capture_via_screencapture(None) {
            Ok(img) => Ok((img, logical_size, "screencapture")),
            Err(cli_err) => Err(anyhow!(
                "macOS display capture failed (xcap: {xcap_err}; screencapture: {cli_err}). Grant Screen Recording permission in System Settings -> Privacy & Security -> Screen Recording."
            )),
        },
    }
}

fn capture(args: &Value) -> Result<Value> {
    let window_id = match args.get("window_id").and_then(Value::as_str) {
        Some(id) if !id.trim().is_empty() => {
            Some(id.trim().parse::<u32>().map_err(|_| anyhow!("Invalid window_id"))?)
        }
        _ => None,
    };

    let (img, logical_size, backend) = capture_frame(window_id)?;
    let pixel_w = img.width();
    let pixel_h = img.height();
    let (logical_w, logical_h) = logical_size.unwrap_or((pixel_w, pixel_h));

    let max_width = args
        .get("width")
        .and_then(Value::as_u64)
        .unwrap_or(1280)
        .clamp(64, 2048) as u32;
    let rgb = img.to_rgb8();
    let scaled = if rgb.width() > max_width {
        let h = ((rgb.height() as u64 * max_width as u64) / rgb.width() as u64).max(1) as u32;
        image::imageops::resize(&rgb, max_width, h, FilterType::Triangle)
    } else {
        rgb
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&scaled)?;
    Ok(json!({
        "image_base64": BASE64.encode(&jpeg),
        "mime_type": "image/jpeg",
        "width": logical_w,
        "height": logical_h,
        "pixel_width": pixel_w,
        "pixel_height": pixel_h,
        "scaled_width": scaled.width(),
        "scaled_height": scaled.height(),
        "capture_backend": backend,
    }))
}

fn open_target(args: &Value) -> Result<Value> {
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing 'target'"))?;
    ensure!(!target.trim().is_empty(), "Target cannot be empty");
    let status = Command::new("open").arg(target).status()?;
    ensure!(status.success(), "open exited with {status}");
    Ok(json!({ "ok": true, "target": target }))
}
