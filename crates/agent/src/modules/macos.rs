use crate::guard::Guard;
use crate::modules::{input, Module};
use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use data_encoding::BASE64;
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage};
use proto::ToolSpec;
use serde_json::{json, Value};
use xcap::{Monitor, Window};

pub struct DesktopModule;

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
            "screen" => capture(&args),
            "click" | "type" | "scroll" => input::dispatch(&tool, &args),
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

fn capture(args: &Value) -> Result<Value> {
    let raw = if let Some(id) = args.get("window_id").and_then(Value::as_str) {
        let wid: u32 = id.parse().map_err(|_| anyhow!("Invalid window_id"))?;
        let win = Window::all()
            .map_err(|e| anyhow!("Could not list windows: {e}"))?
            .into_iter()
            .find(|w| w.id().ok() == Some(wid))
            .ok_or_else(|| anyhow!("Window not found"))?;
        win.capture_image()
            .map_err(|e| anyhow!("Window capture failed: {e}"))?
    } else {
        let monitors = Monitor::all().map_err(|e| anyhow!("No displays found ({e}). On macOS, grant Screen Recording permission in System Settings -> Privacy & Security -> Screen Recording."))?;
        let monitor = monitors
            .into_iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .or_else(|| Monitor::all().ok()?.into_iter().next())
            .ok_or_else(|| anyhow!("No primary display found. On macOS, grant Screen Recording permission in System Settings -> Privacy & Security -> Screen Recording."))?;
        monitor
            .capture_image()
            .map_err(|e| anyhow!("Display capture failed ({e}). On macOS, grant Screen Recording permission in System Settings -> Privacy & Security -> Screen Recording."))?
    };

    let orig_w = raw.width();
    let orig_h = raw.height();
    let max_width = args
        .get("width")
        .and_then(Value::as_u64)
        .unwrap_or(1280)
        .clamp(64, 2048) as u32;
    let rgb = DynamicImage::ImageRgba8(raw).to_rgb8();
    let scaled = if rgb.width() > max_width {
        let h = (rgb.height() * max_width / rgb.width()).max(1);
        image::imageops::resize(&rgb, max_width, h, FilterType::Triangle)
    } else {
        rgb
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&scaled)?;
    Ok(json!({
        "image_base64": BASE64.encode(&jpeg),
        "mime_type": "image/jpeg",
        "width": orig_w,
        "height": orig_h,
        "scaled_width": scaled.width(),
        "scaled_height": scaled.height(),
    }))
}

fn open_target(args: &Value) -> Result<Value> {
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing 'target'"))?;
    ensure!(!target.trim().is_empty(), "Target cannot be empty");
    let status = std::process::Command::new("open").arg(target).status()?;
    ensure!(status.success(), "open exited with {status}");
    Ok(json!({ "ok": true, "target": target }))
}
