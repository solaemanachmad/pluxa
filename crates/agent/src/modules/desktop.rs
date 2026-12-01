use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

pub struct DesktopModule;

#[async_trait]
impl Module for DesktopModule {
    fn name(&self) -> &'static str {
        "desktop"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "screen".to_string(),
                description: "Capture a compressed JPEG screenshot of the primary display (requires full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "width": { "type": "integer", "description": "Max scaled width in pixels (default 1280)" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "click".to_string(),
                description: "Move mouse to (x, y) and click (requires full mode). Coordinates match the screen dimensions returned by 'screen'.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "x": { "type": "integer", "description": "Horizontal pixel coordinate" },
                        "y": { "type": "integer", "description": "Vertical pixel coordinate" },
                        "button": { "type": "string", "enum": ["left", "right", "double"], "description": "Mouse button action (default: left)" }
                    },
                    "required": ["x", "y"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "type".to_string(),
                description: "Type text or press a keyboard shortcut on the target machine (requires full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "text": { "type": "string", "description": "Literal text to type into the focused window" },
                        "key": { "type": "string", "description": "Optional key or combo: enter, tab, esc, backspace, ctrl+c, ctrl+v, ctrl+a, ctrl+s, alt+tab, alt+f4, win" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "scroll".to_string(),
                description: "Scroll the mouse wheel up (positive delta) or down (negative delta) (requires full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "delta": { "type": "integer", "description": "Wheel notches (positive=up, negative=down, e.g. -3 or 3)" },
                        "x": { "type": "integer", "description": "Optional X coordinate before scrolling" },
                        "y": { "type": "integer", "description": "Optional Y coordinate before scrolling" }
                    },
                    "required": ["delta"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "open".to_string(),
                description: "Launch an application, file, or URL on the target machine (requires full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "target": { "type": "string", "description": "App name, file path, or URL (e.g. notepad, calc, https://pluxa.tech)" }
                    },
                    "required": ["target"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "clip".to_string(),
                description: "Read the clipboard (omit 'text') or write text to the clipboard (requires full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "text": { "type": "string", "description": "Optional text to copy to clipboard; omit to read current clipboard" }
                    }
                }),
                annotations: None,
            },
        ]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;

        if !cfg!(target_os = "windows") {
            return Err(anyhow!(
                "Desktop GUI module currently supports Windows workstations (this agent is {}).",
                std::env::consts::OS
            ));
        }

        match tool {
            "screen" => capture_screen(&args).await,
            "click" => mouse_click(&args).await,
            "type" => keyboard_type(&args).await,
            "scroll" => mouse_scroll(&args).await,
            "open" => open_target(&args).await,
            "clip" => clipboard_op(&args).await,
            other => Err(anyhow!("Unsupported desktop tool: {}", other)),
        }
    }
}

async fn run_ps(script: &str, timeout_secs: u64) -> Result<String> {
    let output = tokio::time::timeout(
        Duration::from_secs(timeout_secs),
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output(),
    )
    .await
    .map_err(|_| anyhow!("Desktop action timed out after {}s", timeout_secs))??;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(anyhow!("Desktop action failed: {}", err));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn ps_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

async fn capture_screen(args: &Value) -> Result<Value> {
    let max_w = args
        .get("width")
        .and_then(|v| v.as_i64())
        .unwrap_or(1280)
        .clamp(320, 2560);

    let script = format!(
        r#"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$w = $bounds.Width
$h = $bounds.Height
$bmp = New-Object System.Drawing.Bitmap($w, $h)
$gfx = [System.Drawing.Graphics]::FromImage($bmp)
$gfx.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$gfx.Dispose()

$sw = $w
$sh = $h
$outBmp = $bmp
if ($w -gt {max_w}) {{
    $sw = {max_w}
    $sh = [int]([Math]::Round($h * ({max_w} / [double]$w)))
    $resized = New-Object System.Drawing.Bitmap($sw, $sh)
    $rg = [System.Drawing.Graphics]::FromImage($resized)
    $rg.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $rg.DrawImage($bmp, 0, 0, $sw, $sh)
    $rg.Dispose()
    $bmp.Dispose()
    $outBmp = $resized
}}

$ms = New-Object System.IO.MemoryStream
$codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object {{ $_.MimeType -eq 'image/jpeg' }} | Select-Object -First 1
$ep = New-Object System.Drawing.Imaging.EncoderParameters(1)
$ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, 70L)
$outBmp.Save($ms, $codec, $ep)
$outBmp.Dispose()
$b64 = [Convert]::ToBase64String($ms.ToArray())
$ms.Dispose()
@{{ width = $w; height = $h; scaled_width = $sw; scaled_height = $sh; mime_type = 'image/jpeg'; image_base64 = $b64 }} | ConvertTo-Json -Compress
"#
    );

    let raw = run_ps(&script, 15).await?;
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| anyhow!("Failed to parse screenshot output: {}", e))?;
    Ok(val)
}

async fn mouse_click(args: &Value) -> Result<Value> {
    let x = args
        .get("x")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow!("Missing 'x' coordinate"))?;
    let y = args
        .get("y")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow!("Missing 'y' coordinate"))?;
    let button = args
        .get("button")
        .and_then(|v| v.as_str())
        .unwrap_or("left");

    let click_ops = match button {
        "right" => "[PluxaMouse]::mouse_event(0x0008,0,0,0,0); [PluxaMouse]::mouse_event(0x0010,0,0,0,0);",
        "double" => "[PluxaMouse]::mouse_event(0x0002,0,0,0,0); [PluxaMouse]::mouse_event(0x0004,0,0,0,0); Start-Sleep -Milliseconds 60; [PluxaMouse]::mouse_event(0x0002,0,0,0,0); [PluxaMouse]::mouse_event(0x0004,0,0,0,0);",
        _ => "[PluxaMouse]::mouse_event(0x0002,0,0,0,0); [PluxaMouse]::mouse_event(0x0004,0,0,0,0);",
    };

    let script = format!(
        r#"
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class PluxaMouse {{ [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y); [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, int dx, int dy, int dwData, int dwExtraInfo); }}'
[PluxaMouse]::SetCursorPos({x}, {y}) | Out-Null
Start-Sleep -Milliseconds 30
{click_ops}
"#
    );

    run_ps(&script, 10).await?;
    Ok(json!({ "ok": true, "action": "click", "x": x, "y": y, "button": button }))
}

async fn mouse_scroll(args: &Value) -> Result<Value> {
    let delta = args
        .get("delta")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| anyhow!("Missing 'delta' parameter"))?;
    let wheel_units = delta.clamp(-50, 50) * 120;

    let move_cmd = match (
        args.get("x").and_then(|v| v.as_i64()),
        args.get("y").and_then(|v| v.as_i64()),
    ) {
        (Some(x), Some(y)) => format!("[PluxaMouse]::SetCursorPos({x}, {y}) | Out-Null;"),
        _ => String::new(),
    };

    let script = format!(
        r#"
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class PluxaMouse {{ [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y); [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, int dx, int dy, int dwData, int dwExtraInfo); }}'
{move_cmd}
[PluxaMouse]::mouse_event(0x0800, 0, 0, {wheel_units}, 0)
"#
    );

    run_ps(&script, 10).await?;
    Ok(json!({ "ok": true, "action": "scroll", "delta": delta }))
}

async fn keyboard_type(args: &Value) -> Result<Value> {
    let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
    let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("");

    if text.is_empty() && key.is_empty() {
        return Err(anyhow!("Provide either 'text' or 'key'"));
    }

    if !text.is_empty() {
        let quoted = ps_single_quote(text);
        // Copy text to clipboard and paste via Ctrl+V for fast, Unicode-safe typing
        let script = format!(
            r#"
Add-Type -AssemblyName System.Windows.Forms
Set-Clipboard -Value {quoted}
Start-Sleep -Milliseconds 40
[System.Windows.Forms.SendKeys]::SendWait('^v')
"#
        );
        run_ps(&script, 10).await?;
    }

    if !key.is_empty() {
        let send_seq = match key.trim().to_lowercase().as_str() {
            "enter" | "return" => "{ENTER}",
            "tab" => "{TAB}",
            "esc" | "escape" => "{ESC}",
            "backspace" => "{BACKSPACE}",
            "delete" | "del" => "{DELETE}",
            "up" => "{UP}",
            "down" => "{DOWN}",
            "left" => "{LEFT}",
            "right" => "{RIGHT}",
            "ctrl+c" => "^c",
            "ctrl+v" => "^v",
            "ctrl+a" => "^a",
            "ctrl+s" => "^s",
            "ctrl+z" => "^z",
            "ctrl+w" => "^w",
            "ctrl+l" => "^l",
            "alt+tab" => "%{TAB}",
            "alt+f4" => "%{F4}",
            "win" => "^{ESC}",
            other => {
                return Err(anyhow!("Unsupported key shortcut: '{}'", other));
            }
        };
        let script = format!(
            r#"
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.SendKeys]::SendWait('{send_seq}')
"#
        );
        run_ps(&script, 10).await?;
    }

    Ok(json!({ "ok": true, "action": "type", "typed_len": text.len(), "key": key }))
}

async fn open_target(args: &Value) -> Result<Value> {
    let target = args
        .get("target")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("Missing 'target' parameter"))?;

    let quoted = ps_single_quote(target);
    let script = format!("Start-Process -FilePath {quoted}");
    run_ps(&script, 10).await?;
    Ok(json!({ "ok": true, "action": "open", "target": target }))
}

async fn clipboard_op(args: &Value) -> Result<Value> {
    if let Some(text) = args.get("text").and_then(|v| v.as_str()) {
        let quoted = ps_single_quote(text);
        let script = format!("Set-Clipboard -Value {quoted}");
        run_ps(&script, 8).await?;
        Ok(json!({ "ok": true, "action": "clip_write", "length": text.len() }))
    } else {
        let content = run_ps("Get-Clipboard -Raw", 8).await?;
        Ok(json!({ "ok": true, "action": "clip_read", "text": content }))
    }
}
