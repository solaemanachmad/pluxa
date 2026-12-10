use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};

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
                description: "List visible top-level windows on the current Windows desktop.".into(),
                input_schema: json!({ "type": "object", "properties": { "device": { "type": "string" } } }),
                annotations: None,
            },
            ToolSpec {
                name: "desktop_focus".into(),
                description: "Restore if minimized and bring a visible window to the foreground on Windows.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string" },
                        "window_id": { "type": "string" },
                        "process_id": { "type": "integer", "minimum": 1 }
                    },
                    "required": ["window_id", "process_id"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "screen".to_string(),
                description: "Capture a compressed JPEG screenshot of the primary display (requires full mode). Returns native width/height and scaled_width/scaled_height.".to_string(),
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
                description: "Move mouse to (x, y) and click (requires full mode). Set coord_space='image' when using coordinates measured from the scaled 'screen' JPEG image, or 'screen' (default) for native screen pixels.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "x": { "type": "integer", "description": "Horizontal pixel coordinate" },
                        "y": { "type": "integer", "description": "Vertical pixel coordinate" },
                        "button": { "type": "string", "enum": ["left", "right", "double"], "description": "Mouse button action (default: left)" },
                        "coord_space": { "type": "string", "enum": ["screen", "image"], "description": "Coordinate space: 'screen' (native pixels) or 'image' (auto-scales from latest screenshot)" },
                        "image_width": { "type": "integer", "description": "Optional source image width when scaling coordinates" },
                        "image_height": { "type": "integer", "description": "Optional source image height when scaling coordinates" }
                    },
                    "required": ["x", "y"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "type".to_string(),
                description: "Type text and/or press any keyboard shortcut combo on the target machine (requires full mode). Supports combos like ctrl+c, ctrl+v, ctrl+t, ctrl+l, ctrl+shift+t, shift+tab, alt+tab, f5, space, enter.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "text": { "type": "string", "description": "Literal text to type into the focused window" },
                        "key": { "type": "string", "description": "Key or combo (e.g. enter, tab, shift+tab, space, esc, backspace, ctrl+a, ctrl+c, ctrl+v, ctrl+l, ctrl+t, ctrl+r, ctrl+f, ctrl+shift+t, f5, alt+tab, alt+f4, win)" }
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
                        "y": { "type": "integer", "description": "Optional Y coordinate before scrolling" },
                        "coord_space": { "type": "string", "enum": ["screen", "image"] }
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
                name: "wait".to_string(),
                description: "Pause briefly (50-15000 ms) to let an application, page, or dialog finish loading before the next action.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "ms": { "type": "integer", "minimum": 50, "maximum": 15000, "description": "Milliseconds to wait (default 1000)" }
                    }
                }),
                annotations: None,
            },
        ]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;

        if tool == "wait" {
            let ms = args
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(1000)
                .clamp(50, 15_000);
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            return Ok(json!({ "ok": true, "waited_ms": ms }));
        }

        #[cfg(not(windows))]
        {
            let _ = (tool, args);
            return Err(anyhow!(
                "Desktop GUI module currently supports Windows workstations (this agent is {}).",
                std::env::consts::OS
            ));
        }

        #[cfg(windows)]
        {
            let tool = tool.to_string();
            tokio::task::spawn_blocking(move || win32::dispatch(&tool, &args))
                .await
                .map_err(|e| anyhow!("Desktop worker failed: {}", e))?
        }
    }
}

/// Scales (x, y) from screenshot image coordinates into native screen coordinates when requested.
pub fn resolve_screen_coords(
    x: i32,
    y: i32,
    coord_space: &str,
    explicit_img: Option<(i32, i32)>,
    last_capture: Option<(i32, i32, i32, i32)>,
    native_fallback: (i32, i32),
) -> (i32, i32) {
    if coord_space.eq_ignore_ascii_case("image") || explicit_img.is_some() {
        let (native_w, native_h, img_w, img_h) = match (explicit_img, last_capture) {
            (Some((iw, ih)), Some((nw, nh, _, _))) if iw > 0 && ih > 0 => (nw, nh, iw, ih),
            (Some((iw, ih)), None) if iw > 0 && ih > 0 => (native_fallback.0, native_fallback.1, iw, ih),
            (None, Some((nw, nh, sw, sh))) if sw > 0 && sh > 0 => (nw, nh, sw, sh),
            _ => return (x, y),
        };
        let sx = ((x as f64) * (native_w as f64) / (img_w as f64)).round() as i32;
        let sy = ((y as f64) * (native_h as f64) / (img_h as f64)).round() as i32;
        return (sx.clamp(0, native_w.saturating_sub(1)), sy.clamp(0, native_h.saturating_sub(1)));
    }
    (x, y)
}

#[cfg(windows)]
mod win32 {
    use super::resolve_screen_coords;
    use anyhow::{anyhow, Result};
    use data_encoding::BASE64;
    use image::codecs::jpeg::JpegEncoder;
    use image::imageops::FilterType;
    use image::RgbImage;
    use serde_json::{json, Value};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use std::sync::Mutex;
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{BOOL, GlobalFree, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
        SRCCOPY,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        mouse_event, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
        VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8,
        VK_F9, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN,
        VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, CreateWindowExW, DestroyWindow, EnumWindows, GetForegroundWindow,
        GetSystemMetrics, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetCursorPos, SetForegroundWindow, ShowWindow, HWND_MESSAGE, SM_CXSCREEN,
        SM_CYSCREEN, SW_RESTORE, SW_SHOWNORMAL,
    };

    const CF_UNICODETEXT: u32 = 13;
    static LAST_CAPTURE: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);

    pub fn dispatch(tool: &str, args: &Value) -> Result<Value> {
        match tool {
            "desktop_windows" => list_windows(),
            "desktop_focus" => focus_window(args),
            "screen" => capture_screen(args),
            "click" => mouse_click(args),
            "type" => keyboard_type(args),
            "scroll" => mouse_scroll(args),
            "open" => open_target(args),
            other => Err(anyhow!("Unknown desktop tool '{}'", other)),
        }
    }

    const MAX_WINDOWS: usize = 256;

    fn list_windows() -> Result<Value> {
        let mut handles = Vec::<usize>::new();
        unsafe extern "system" fn collect(handle: HWND, context: LPARAM) -> BOOL {
            let windows = unsafe { &mut *(context as *mut Vec<usize>) };
            if windows.len() == MAX_WINDOWS {
                return 0;
            }
            if unsafe { IsWindowVisible(handle) } != 0 {
                windows.push(handle as usize);
            }
            1
        }
        let success = unsafe { EnumWindows(Some(collect), &mut handles as *mut _ as LPARAM) };
        let truncated = handles.len() == MAX_WINDOWS;
        anyhow::ensure!(
            success != 0 || truncated,
            "Could not enumerate desktop windows"
        );

        let windows: Vec<Value> = handles
            .into_iter()
            .filter_map(|id| {
                let handle = id as HWND;
                let mut title = [0u16; 512];
                let mut process_id = 0;
                let mut bounds = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let len = unsafe { GetWindowTextW(handle, title.as_mut_ptr(), title.len() as i32) };
                unsafe { GetWindowThreadProcessId(handle, &mut process_id) };
                if len == 0 || process_id == 0 || unsafe { GetWindowRect(handle, &mut bounds) } == 0
                {
                    return None;
                }
                Some(json!({
                    "window_id": format!("{id:x}"),
                    "process_id": process_id,
                    "title": String::from_utf16_lossy(&title[..len as usize]),
                    "minimized": unsafe { IsIconic(handle) } != 0,
                    "bounds": { "left": bounds.left, "top": bounds.top,
                                "right": bounds.right, "bottom": bounds.bottom }
                }))
            })
            .collect();
        Ok(json!({ "windows": windows, "truncated": truncated }))
    }

    fn focus_window(args: &Value) -> Result<Value> {
        let window_id = args
            .get("window_id")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Window ID is required"))?;
        let process_id = args
            .get("process_id")
            .and_then(Value::as_u64)
            .and_then(|id| u32::try_from(id).ok())
            .filter(|id| *id != 0)
            .ok_or_else(|| anyhow!("Valid process ID is required"))?;
        let handle = usize::from_str_radix(window_id, 16)? as HWND;
        let mut actual_process = 0;
        let target_thread = unsafe { GetWindowThreadProcessId(handle, &mut actual_process) };
        anyhow::ensure!(
            actual_process == process_id && unsafe { IsWindowVisible(handle) } != 0,
            "Window is no longer visible or its identity changed"
        );

        unsafe {
            if IsIconic(handle) != 0 {
                ShowWindow(handle, SW_RESTORE);
            }
            let fg = GetForegroundWindow();
            let fg_thread = if !fg.is_null() {
                GetWindowThreadProcessId(fg, ptr::null_mut())
            } else {
                0
            };
            let current_thread = GetCurrentThreadId();
            let attached_fg = fg_thread != 0
                && fg_thread != current_thread
                && AttachThreadInput(current_thread, fg_thread, 1) != 0;
            let attached_target = target_thread != 0
                && target_thread != current_thread
                && target_thread != fg_thread
                && AttachThreadInput(current_thread, target_thread, 1) != 0;

            let _ = BringWindowToTop(handle);
            let mut ok = SetForegroundWindow(handle) != 0;
            if !ok {
                // Fallback: synthetic Alt tap satisfies Windows foreground lock rules
                tap_vk(VK_MENU);
                let _ = BringWindowToTop(handle);
                ok = SetForegroundWindow(handle) != 0;
            }

            if attached_target {
                let _ = AttachThreadInput(current_thread, target_thread, 0);
            }
            if attached_fg {
                let _ = AttachThreadInput(current_thread, fg_thread, 0);
            }

            anyhow::ensure!(
                ok || GetForegroundWindow() == handle,
                "Windows did not allow this window to acquire focus"
            );
        }

        Ok(json!({ "focused": true, "window_id": window_id, "process_id": process_id }))
    }

    fn capture_screen(args: &Value) -> Result<Value> {
        let max_w = args
            .get("width")
            .and_then(|v| v.as_u64())
            .unwrap_or(1280)
            .clamp(320, 2560) as u32;

        unsafe {
            let w = GetSystemMetrics(SM_CXSCREEN);
            let h = GetSystemMetrics(SM_CYSCREEN);
            if w <= 0 || h <= 0 {
                return Err(anyhow!("Unable to query primary screen dimensions"));
            }

            let screen_dc = GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return Err(anyhow!("GetDC failed"));
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmp = CreateCompatibleBitmap(screen_dc, w, h);
            let old = SelectObject(mem_dc, bmp);

            let ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, 0, 0, SRCCOPY);
            if ok == 0 {
                SelectObject(mem_dc, old);
                DeleteObject(bmp);
                DeleteDC(mem_dc);
                ReleaseDC(ptr::null_mut(), screen_dc);
                return Err(anyhow!("BitBlt screen capture failed"));
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [std::mem::zeroed(); 1],
            };

            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(
                mem_dc,
                bmp,
                0,
                h as u32,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            SelectObject(mem_dc, old);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);

            if lines == 0 {
                return Err(anyhow!("GetDIBits failed"));
            }

            let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
            for px in bgra.chunks_exact(4) {
                rgb.push(px[2]);
                rgb.push(px[1]);
                rgb.push(px[0]);
            }

            let img = RgbImage::from_raw(w as u32, h as u32, rgb)
                .ok_or_else(|| anyhow!("Failed to construct RGB buffer"))?;

            let (sw, sh, out_img) = if (w as u32) > max_w {
                let target_h = ((h as f64) * (max_w as f64 / w as f64)).round().max(1.0) as u32;
                let resized = image::imageops::resize(&img, max_w, target_h, FilterType::Triangle);
                (max_w, target_h, resized)
            } else {
                (w as u32, h as u32, img)
            };

            if let Ok(mut guard) = LAST_CAPTURE.lock() {
                *guard = Some((w, h, sw as i32, sh as i32));
            }

            let mut jpeg = Vec::with_capacity(64 * 1024);
            let mut enc = JpegEncoder::new_with_quality(&mut jpeg, 72);
            enc.encode(&out_img, sw, sh, image::ExtendedColorType::Rgb8)
                .map_err(|e| anyhow!("JPEG encode failed: {}", e))?;

            Ok(json!({
                "width": w,
                "height": h,
                "scaled_width": sw,
                "scaled_height": sh,
                "mime_type": "image/jpeg",
                "image_base64": BASE64.encode(&jpeg)
            }))
        }
    }

    fn resolve_coords_from_args(args: &Value, raw_x: i32, raw_y: i32) -> (i32, i32) {
        let coord_space = args
            .get("coord_space")
            .and_then(Value::as_str)
            .unwrap_or("screen");
        let explicit_img = match (
            args.get("image_width").and_then(Value::as_i64),
            args.get("image_height").and_then(Value::as_i64),
        ) {
            (Some(iw), Some(ih)) if iw > 0 && ih > 0 => Some((iw as i32, ih as i32)),
            _ => None,
        };
        let last = LAST_CAPTURE.lock().ok().and_then(|g| *g);
        let native = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        resolve_screen_coords(raw_x, raw_y, coord_space, explicit_img, last, native)
    }

    fn mouse_click(args: &Value) -> Result<Value> {
        let raw_x = args
            .get("x")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("Missing 'x' coordinate"))? as i32;
        let raw_y = args
            .get("y")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("Missing 'y' coordinate"))? as i32;
        let (x, y) = resolve_coords_from_args(args, raw_x, raw_y);
        let button = args
            .get("button")
            .and_then(|v| v.as_str())
            .unwrap_or("left");

        unsafe {
            SetCursorPos(x, y);
            thread::sleep(Duration::from_millis(25));
            match button {
                "right" => {
                    mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
                }
                "double" => {
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                    thread::sleep(Duration::from_millis(55));
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
                _ => {
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
            }
        }
        Ok(json!({ "ok": true, "action": "click", "x": x, "y": y, "button": button }))
    }

    fn mouse_scroll(args: &Value) -> Result<Value> {
        let delta = args
            .get("delta")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("Missing 'delta' parameter"))?;
        let wheel_units = (delta.clamp(-50, 50) * 120) as i32;

        unsafe {
            if let (Some(raw_x), Some(raw_y)) = (
                args.get("x").and_then(|v| v.as_i64()),
                args.get("y").and_then(|v| v.as_i64()),
            ) {
                let (x, y) = resolve_coords_from_args(args, raw_x as i32, raw_y as i32);
                SetCursorPos(x, y);
            }
            mouse_event(MOUSEEVENTF_WHEEL, 0, 0, wheel_units, 0);
        }
        Ok(json!({ "ok": true, "action": "scroll", "delta": delta }))
    }

    fn send_vk(vk: u16, up: bool) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn tap_vk(vk: u16) {
        send_vk(vk, false);
        send_vk(vk, true);
    }

    fn parse_vk_combo(combo: &str) -> Result<Vec<u16>> {
        let mut keys = Vec::new();
        for part in combo.split('+') {
            let token = part.trim().to_ascii_lowercase();
            let vk = match token.as_str() {
                "ctrl" | "control" => VK_CONTROL,
                "alt" | "option" => VK_MENU,
                "shift" => VK_SHIFT,
                "win" | "cmd" | "super" | "meta" => VK_LWIN,
                "enter" | "return" => VK_RETURN,
                "tab" => VK_TAB,
                "esc" | "escape" => VK_ESCAPE,
                "backspace" => VK_BACK,
                "delete" | "del" => VK_DELETE,
                "space" => VK_SPACE,
                "up" => VK_UP,
                "down" => VK_DOWN,
                "left" => VK_LEFT,
                "right" => VK_RIGHT,
                "home" => VK_HOME,
                "end" => VK_END,
                "pageup" | "pgup" => VK_PRIOR,
                "pagedown" | "pgdn" => VK_NEXT,
                "insert" | "ins" => VK_INSERT,
                "f1" => VK_F1,
                "f2" => VK_F2,
                "f3" => VK_F3,
                "f4" => VK_F4,
                "f5" => VK_F5,
                "f6" => VK_F6,
                "f7" => VK_F7,
                "f8" => VK_F8,
                "f9" => VK_F9,
                "f10" => VK_F10,
                "f11" => VK_F11,
                "f12" => VK_F12,
                s if s.len() == 1 => {
                    let b = s.as_bytes()[0];
                    if b.is_ascii_alphabetic() {
                        b.to_ascii_uppercase() as u16
                    } else if b.is_ascii_digit() {
                        b as u16
                    } else {
                        return Err(anyhow!("Unsupported key token: '{}'", token));
                    }
                }
                other => return Err(anyhow!("Unsupported key shortcut: '{}'", other)),
            };
            keys.push(vk);
        }
        anyhow::ensure!(!keys.is_empty(), "Key shortcut cannot be empty");
        Ok(keys)
    }

    fn type_unicode(text: &str) {
        let mut inputs = Vec::new();
        for unit in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if !inputs.is_empty() {
            unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                );
            }
        }
    }

    fn keyboard_type(args: &Value) -> Result<Value> {
        let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("");

        if text.is_empty() && key.is_empty() {
            return Err(anyhow!("Provide either 'text' or 'key'"));
        }

        if !text.is_empty() {
            type_unicode(text);
            if !key.is_empty() {
                thread::sleep(Duration::from_millis(40));
            }
        }

        if !key.is_empty() {
            let vks = parse_vk_combo(key)?;
            for vk in &vks[..vks.len().saturating_sub(1)] {
                send_vk(*vk, false);
            }
            if let Some(last) = vks.last() {
                tap_vk(*last);
            }
            for vk in vks[..vks.len().saturating_sub(1)].iter().rev() {
                send_vk(*vk, true);
            }
        }

        Ok(json!({ "ok": true, "action": "type", "typed_len": text.len(), "key": key }))
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn open_target(args: &Value) -> Result<Value> {
        let target = args
            .get("target")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Missing 'target' parameter"))?;

        let op = to_wide("open");
        let file = to_wide(target);
        let res = unsafe {
            ShellExecuteW(
                ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                ptr::null(),
                ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as isize) <= 32 {
            return Err(anyhow!("ShellExecuteW failed for '{}'", target));
        }
        Ok(json!({ "ok": true, "action": "open", "target": target }))
    }

    pub const MAX_CLIPBOARD_UNITS: usize = 65_536;

    struct OpenClipboardGuard;

    impl OpenClipboardGuard {
        fn open(owner: HWND) -> Result<Self> {
            anyhow::ensure!(unsafe { OpenClipboard(owner) } != 0, "OpenClipboard failed");
            Ok(Self)
        }
    }

    impl Drop for OpenClipboardGuard {
        fn drop(&mut self) {
            unsafe { CloseClipboard() };
        }
    }

    struct ClipboardOwner(HWND);

    impl Drop for ClipboardOwner {
        fn drop(&mut self) {
            unsafe { DestroyWindow(self.0) };
        }
    }

    pub fn clipboard_op(text: Option<&str>) -> Result<Value> {
        if let Some(text) = text {
            anyhow::ensure!(
                !text.contains('\0') && text.encode_utf16().count() <= MAX_CLIPBOARD_UNITS,
                "Clipboard text contains a null character or exceeds the size limit"
            );
            let class = to_wide("STATIC");
            let owner = unsafe {
                CreateWindowExW(0, class.as_ptr(), ptr::null(), 0, 0, 0, 0, 0,
                    HWND_MESSAGE, ptr::null_mut(), ptr::null_mut(), ptr::null())
            };
            anyhow::ensure!(!owner.is_null(), "Could not create a clipboard owner");
            let owner = ClipboardOwner(owner);
            let _clipboard = OpenClipboardGuard::open(owner.0)?;
            let wide = to_wide(text);
            unsafe {
                let memory = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(wide.as_slice()));
                anyhow::ensure!(!memory.is_null(), "GlobalAlloc failed");
                let dst = GlobalLock(memory).cast::<u16>();
                if dst.is_null() {
                    GlobalFree(memory);
                    return Err(anyhow!("GlobalLock failed"));
                }
                ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(memory);
                if EmptyClipboard() == 0 || SetClipboardData(CF_UNICODETEXT, memory).is_null() {
                    GlobalFree(memory);
                    return Err(anyhow!("Could not set clipboard data"));
                }
            }
            return Ok(json!({ "ok": true, "action": "clip_write", "length": text.len() }));
        }

        let _clipboard = OpenClipboardGuard::open(ptr::null_mut())?;
        let text = unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                String::new()
            } else {
                let units = (GlobalSize(handle) / size_of::<u16>()).min(MAX_CLIPBOARD_UNITS + 1);
                let data = GlobalLock(handle).cast::<u16>();
                anyhow::ensure!(!data.is_null(), "GlobalLock failed");
                let bounded = std::slice::from_raw_parts(data, units);
                let text = bounded.iter().position(|unit| *unit == 0)
                    .map(|end| String::from_utf16_lossy(&bounded[..end]));
                GlobalUnlock(handle);
                text.ok_or_else(|| anyhow!("Clipboard text is unterminated or exceeds the size limit"))?
            }
        };
        Ok(json!({ "ok": true, "action": "clip_read", "text": text }))
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_screen_coords;

    #[test]
    fn scales_image_coordinates_to_native_screen() {
        let (x, y) = resolve_screen_coords(
            640,
            360,
            "image",
            None,
            Some((1920, 1080, 1280, 720)),
            (1920, 1080),
        );
        assert_eq!((x, y), (960, 540));

        let (sx, sy) = resolve_screen_coords(
            640,
            360,
            "screen",
            None,
            Some((1920, 1080, 1280, 720)),
            (1920, 1080),
        );
        assert_eq!((sx, sy), (640, 360));
    }
}
