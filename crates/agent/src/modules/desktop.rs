use crate::guard::Guard;
use crate::modules::som::{
    resolve_screen_coords_with_origin, CaptureTransform,
};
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
                name: "ui".into(),
                description: "Inspect the active (or specified) Windows app via Windows UI Automation and return a Set-of-Mark annotated screenshot plus numbered interactive elements (buttons, inputs, links, tabs, Save As controls). Follow up with click(element_id=N) or type(element_id=N, text='...') for exact, human-like control without pixel guessing.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "window_id": { "type": "string", "description": "Optional hex window_id from desktop_windows (default: active foreground window)" },
                        "crop": { "type": "boolean", "description": "Crop screenshot tightly to the target window for crisp readability (default: true)" },
                        "annotate": { "type": "boolean", "description": "Draw Set-of-Mark numbered boxes [1], [2], ... onto the screenshot (default: true)" },
                        "width": { "type": "integer", "description": "Max scaled JPEG width in pixels (default 1280, max 2560)" },
                        "max_elements": { "type": "integer", "minimum": 1, "maximum": 200, "description": "Max interactive elements to return (default 100)" },
                        "filter": { "type": "string", "description": "Optional substring filter on element name, role, or value (e.g. 'Save', 'PDF', 'Button')" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "screen".to_string(),
                description: "Capture a compressed JPEG screenshot of the primary display or a specific window (requires full mode). Returns native width/height, origin_x/origin_y, and scaled_width/scaled_height.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "window_id": { "type": "string", "description": "Optional hex window_id to capture only that window" },
                        "width": { "type": "integer", "description": "Max scaled width in pixels (default 1280)" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "click".to_string(),
                description: "Click or hover on a UI element by element_id (from 'ui') or by (x, y) coordinates (requires full mode). Supports button='left'|'right'|'double'|'hover'. Set coord_space='image' when using coordinates measured from a scaled 'screen'/'ui' JPEG.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "element_id": { "type": "integer", "minimum": 1, "description": "Element ID from the latest 'ui' call (preferred over raw x/y)" },
                        "x": { "type": "integer", "description": "Horizontal pixel coordinate (used when element_id is omitted)" },
                        "y": { "type": "integer", "description": "Vertical pixel coordinate (used when element_id is omitted)" },
                        "button": { "type": "string", "enum": ["left", "right", "double", "hover"], "description": "Mouse action (default: left; use 'hover' to move without clicking)" },
                        "coord_space": { "type": "string", "enum": ["screen", "image"], "description": "Coordinate space: 'screen' (native pixels) or 'image' (auto-scales from latest screenshot)" },
                        "image_width": { "type": "integer", "description": "Optional source image width when scaling coordinates" },
                        "image_height": { "type": "integer", "description": "Optional source image height when scaling coordinates" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "drag".to_string(),
                description: "Smoothly drag the mouse from a starting point/element to a target point/element (for drag-and-drop, scrollbars, sliders, or text selection; requires full mode).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "from_element": { "type": "integer", "minimum": 1, "description": "Start element ID from latest 'ui' call" },
                        "to_element": { "type": "integer", "minimum": 1, "description": "End element ID from latest 'ui' call" },
                        "from_x": { "type": "integer", "description": "Start X coordinate" },
                        "from_y": { "type": "integer", "description": "Start Y coordinate" },
                        "to_x": { "type": "integer", "description": "End X coordinate" },
                        "to_y": { "type": "integer", "description": "End Y coordinate" },
                        "coord_space": { "type": "string", "enum": ["screen", "image"], "description": "Coordinate space for raw coordinates (default: screen)" },
                        "duration_ms": { "type": "integer", "minimum": 50, "maximum": 2000, "description": "Drag duration in ms (default: 220)" }
                    }
                }),
                annotations: None,
            },
            ToolSpec {
                name: "type".to_string(),
                description: "Type text and/or press any keyboard shortcut combo on the target machine (requires full mode). Optionally pass element_id (from 'ui') to focus an input first, clear=true to replace existing text, and repeat=N for repeated keys like pagedown.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "device": { "type": "string", "description": "Target machine name or ID" },
                        "element_id": { "type": "integer", "minimum": 1, "description": "Optional element ID from latest 'ui' call to click and focus before typing" },
                        "clear": { "type": "boolean", "description": "Select all (Ctrl+A) and clear existing field text before typing" },
                        "text": { "type": "string", "description": "Literal text to type into the focused window" },
                        "key": { "type": "string", "description": "Key or combo (e.g. enter, tab, shift+tab, space, esc, backspace, pagedown, ctrl+a, ctrl+c, ctrl+v, ctrl+s, ctrl+l, ctrl+t, ctrl+shift+s, f5, alt+tab, alt+f4, win)" },
                        "repeat": { "type": "integer", "minimum": 1, "maximum": 20, "description": "Number of times to press 'key' (default: 1)" }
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
    let cap = last_capture.map(|(nw, nh, sw, sh)| CaptureTransform {
        origin_x: 0,
        origin_y: 0,
        native_w: nw,
        native_h: nh,
        scaled_w: sw,
        scaled_h: sh,
    });
    resolve_screen_coords_with_origin(x, y, coord_space, explicit_img, cap, native_fallback)
}

#[cfg(windows)]
mod win32 {
    use crate::modules::som::{
        annotate_som, encode_utf16le_base64, parse_uia_elements_json,
        resolve_screen_coords_with_origin, CaptureTransform, UiElement,
    };
    use anyhow::{anyhow, Result};
    use std::os::windows::process::CommandExt;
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
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    static LAST_CAPTURE: Mutex<Option<CaptureTransform>> = Mutex::new(None);
    static LAST_UI_ELEMENTS: Mutex<Vec<UiElement>> = Mutex::new(Vec::new());

    pub fn dispatch(tool: &str, args: &Value) -> Result<Value> {
        match tool {
            "desktop_windows" => list_windows(),
            "desktop_focus" => focus_window(args),
            "ui" => inspect_ui(args),
            "screen" => capture_screen(args),
            "click" => mouse_click(args),
            "drag" => mouse_drag(args),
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

    fn resolve_target_window(args: &Value) -> Result<(HWND, u32, String, RECT)> {
        let handle = if let Some(wid) = args
            .get("window_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let h = usize::from_str_radix(wid, 16)
                .map_err(|_| anyhow!("Invalid hex window_id '{}'", wid))?
                as HWND;
            anyhow::ensure!(
                !h.is_null() && unsafe { IsWindowVisible(h) } != 0,
                "Specified window '{}' is no longer visible",
                wid
            );
            h
        } else {
            let fg = unsafe { GetForegroundWindow() };
            anyhow::ensure!(!fg.is_null(), "No active foreground window found");
            fg
        };

        let mut pid = 0u32;
        let mut title_buf = [0u16; 512];
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let title_len = unsafe {
            GetWindowThreadProcessId(handle, &mut pid);
            GetWindowRect(handle, &mut rect);
            GetWindowTextW(handle, title_buf.as_mut_ptr(), title_buf.len() as i32)
        };
        let title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };
        Ok((handle, pid, title, rect))
    }

    fn capture_region_rgb(region: Option<RECT>, max_w: u32) -> Result<(RgbImage, CaptureTransform)> {
        unsafe {
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            if screen_w <= 0 || screen_h <= 0 {
                return Err(anyhow!("Unable to query primary screen dimensions"));
            }

            let (ox, oy, w, h) = if let Some(r) = region {
                let left = r.left.clamp(0, screen_w.saturating_sub(1));
                let top = r.top.clamp(0, screen_h.saturating_sub(1));
                let right = r.right.clamp(left + 1, screen_w);
                let bottom = r.bottom.clamp(top + 1, screen_h);
                let rw = right - left;
                let rh = bottom - top;
                if rw >= 32 && rh >= 32 {
                    (left, top, rw, rh)
                } else {
                    (0, 0, screen_w, screen_h)
                }
            } else {
                (0, 0, screen_w, screen_h)
            };

            let screen_dc = GetDC(ptr::null_mut());
            if screen_dc.is_null() {
                return Err(anyhow!("GetDC failed"));
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmp = CreateCompatibleBitmap(screen_dc, w, h);
            let old = SelectObject(mem_dc, bmp);

            let ok = BitBlt(mem_dc, 0, 0, w, h, screen_dc, ox, oy, SRCCOPY);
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

            let cap = CaptureTransform {
                origin_x: ox,
                origin_y: oy,
                native_w: w,
                native_h: h,
                scaled_w: sw as i32,
                scaled_h: sh as i32,
            };
            if let Ok(mut guard) = LAST_CAPTURE.lock() {
                *guard = Some(cap);
            }
            Ok((out_img, cap))
        }
    }

    fn encode_jpeg_base64(img: &RgbImage, quality: u8) -> Result<String> {
        let mut jpeg = Vec::with_capacity(64 * 1024);
        let mut enc = JpegEncoder::new_with_quality(&mut jpeg, quality);
        enc.encode(img, img.width(), img.height(), image::ExtendedColorType::Rgb8)
            .map_err(|e| anyhow!("JPEG encode failed: {}", e))?;
        Ok(BASE64.encode(&jpeg))
    }

    fn capture_screen(args: &Value) -> Result<Value> {
        let max_w = args
            .get("width")
            .and_then(|v| v.as_u64())
            .unwrap_or(1280)
            .clamp(320, 2560) as u32;

        let region = if args
            .get("window_id")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            let (_, _, _, rect) = resolve_target_window(args)?;
            Some(rect)
        } else {
            None
        };

        let (out_img, cap) = capture_region_rgb(region, max_w)?;
        let b64 = encode_jpeg_base64(&out_img, 74)?;

        Ok(json!({
            "origin_x": cap.origin_x,
            "origin_y": cap.origin_y,
            "width": cap.native_w,
            "height": cap.native_h,
            "scaled_width": cap.scaled_w,
            "scaled_height": cap.scaled_h,
            "mime_type": "image/jpeg",
            "image_base64": b64
        }))
    }

    fn query_uia_elements(hwnd: HWND, max_elements: usize, filter: Option<&str>) -> Result<Vec<UiElement>> {
        let hwnd_num = hwnd as usize;
        // Collect a bit more before optional Rust-side substring filtering so matches aren't cut off early.
        let fetch_limit = if filter.is_some() {
            (max_elements * 3).min(300)
        } else {
            max_elements
        };
        let ps_script = format!(
            r#"$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$hwnd = [IntPtr]([Int64]{hwnd_num})
$root = [System.Windows.Automation.AutomationElement]::FromHandle($hwnd)
if ($null -eq $root) {{ '[]'; exit 0 }}
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
$wanted = @{{
  'Button'=$true; 'Hyperlink'=$true; 'Edit'=$true; 'Document'=$true;
  'MenuItem'=$true; 'TabItem'=$true; 'ListItem'=$true; 'TreeItem'=$true;
  'DataItem'=$true; 'CheckBox'=$true; 'RadioButton'=$true; 'ComboBox'=$true;
  'SplitButton'=$true; 'Slider'=$true; 'Spinner'=$true
}}
$results = New-Object System.Collections.ArrayList
$queue = New-Object System.Collections.Queue
$queue.Enqueue(@($root, 0))
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$visited = 0
while ($queue.Count -gt 0 -and $results.Count -lt {fetch_limit} -and $visited -lt 1600 -and $sw.ElapsedMilliseconds -lt 3500) {{
  $item = $queue.Dequeue()
  $el = $item[0]; $depth = $item[1]; $visited++
  try {{
    $ct = $el.Current.ControlType.ProgrammaticName -replace '^ControlType\.', ''
    $off = $el.Current.IsOffscreen
    $enabled = $el.Current.IsEnabled
    $rect = $el.Current.BoundingRectangle
    $validRect = (-not [double]::IsInfinity($rect.Left)) -and (-not [double]::IsNaN($rect.Left)) -and ($rect.Width -ge 6) -and ($rect.Height -ge 6)
    if ($depth -gt 0 -and (-not $off) -and $enabled -and $validRect) {{
      $name = [string]$el.Current.Name
      $keep = $wanted.ContainsKey($ct) -or ($ct -eq 'Text' -and $name.Length -gt 0 -and $name.Length -le 120 -and $el.Current.IsKeyboardFocusable)
      if ($keep) {{
        $val = ''
        try {{
          $vp = $null
          if ($el.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$vp)) {{
            $val = [string]$vp.Current.Value
          }}
        }} catch {{}}
        if ($name.Length -gt 0 -or $val.Length -gt 0 -or $ct -in @('Edit','ComboBox','CheckBox','RadioButton','Button')) {{
          [void]$results.Add(@{{
            role = $ct
            name = $name
            value = $val
            rect = @([int][Math]::Round($rect.Left), [int][Math]::Round($rect.Top), [int][Math]::Round($rect.Right), [int][Math]::Round($rect.Bottom))
          }})
        }}
      }}
    }}
    if ($depth -lt 12) {{
      $child = $walker.GetFirstChild($el)
      $sibs = 0
      while ($null -ne $child -and $sibs -lt 80) {{
        $queue.Enqueue(@($child, ($depth + 1)))
        $child = $walker.GetNextSibling($child)
        $sibs++
      }}
    }}
  }} catch {{}}
}}
if ($results.Count -eq 0) {{ '[]' }} else {{ ConvertTo-Json -InputObject $results -Compress -Depth 4 }}"#
        );

        let encoded = encode_utf16le_base64(&ps_script);
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-EncodedCommand", &encoded])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| anyhow!("Failed to run Windows UI Automation helper: {}", e))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        parse_uia_elements_json(&stdout, max_elements, filter)
    }

    fn inspect_ui(args: &Value) -> Result<Value> {
        let (handle, pid, title, rect) = resolve_target_window(args)?;
        let max_w = args
            .get("width")
            .and_then(Value::as_u64)
            .unwrap_or(1280)
            .clamp(320, 2560) as u32;
        let max_elements = args
            .get("max_elements")
            .and_then(Value::as_u64)
            .unwrap_or(100)
            .clamp(1, 200) as usize;
        let crop = args.get("crop").and_then(Value::as_bool).unwrap_or(true);
        let annotate = args.get("annotate").and_then(Value::as_bool).unwrap_or(true);
        let filter = args.get("filter").and_then(Value::as_str);

        let elements = query_uia_elements(handle, max_elements, filter).unwrap_or_default();
        if let Ok(mut cache) = LAST_UI_ELEMENTS.lock() {
            *cache = elements.clone();
        }

        let region = if crop { Some(rect) } else { None };
        let (mut img, cap) = capture_region_rgb(region, max_w)?;
        if annotate && !elements.is_empty() {
            annotate_som(&mut img, &elements, cap);
        }
        let b64 = encode_jpeg_base64(&img, 76)?;

        Ok(json!({
            "window": {
                "window_id": format!("{:x}", handle as usize),
                "process_id": pid,
                "title": title,
                "bounds": {
                    "left": rect.left,
                    "top": rect.top,
                    "right": rect.right,
                    "bottom": rect.bottom
                }
            },
            "annotated": annotate,
            "element_count": elements.len(),
            "elements": elements,
            "origin_x": cap.origin_x,
            "origin_y": cap.origin_y,
            "width": cap.native_w,
            "height": cap.native_h,
            "scaled_width": cap.scaled_w,
            "scaled_height": cap.scaled_h,
            "mime_type": "image/jpeg",
            "image_base64": b64
        }))
    }

    fn lookup_element(id: usize) -> Result<UiElement> {
        let guard = LAST_UI_ELEMENTS
            .lock()
            .map_err(|_| anyhow!("UI element cache unavailable"))?;
        guard
            .iter()
            .find(|el| el.id == id)
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "Element ID {} not found in latest 'ui' snapshot. Call 'ui' first to refresh interactive element IDs.",
                    id
                )
            })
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
        resolve_screen_coords_with_origin(raw_x, raw_y, coord_space, explicit_img, last, native)
    }

    fn click_point(x: i32, y: i32, button: &str) {
        unsafe {
            SetCursorPos(x, y);
            thread::sleep(Duration::from_millis(25));
            match button {
                "hover" => {}
                "right" => {
                    mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, 0);
                    thread::sleep(Duration::from_millis(15));
                    mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
                }
                "double" => {
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    thread::sleep(Duration::from_millis(15));
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                    thread::sleep(Duration::from_millis(55));
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    thread::sleep(Duration::from_millis(15));
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
                _ => {
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    thread::sleep(Duration::from_millis(15));
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
            }
        }
    }

    fn mouse_click(args: &Value) -> Result<Value> {
        let button = args
            .get("button")
            .and_then(|v| v.as_str())
            .unwrap_or("left");

        if let Some(el_id) = args.get("element_id").and_then(Value::as_u64) {
            let el = lookup_element(el_id as usize)?;
            click_point(el.x, el.y, button);
            return Ok(json!({
                "ok": true,
                "action": if button == "hover" { "hover" } else { "click" },
                "element_id": el.id,
                "element_name": el.name,
                "element_role": el.role,
                "x": el.x,
                "y": el.y,
                "button": button
            }));
        }

        let raw_x = args
            .get("x")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("Provide either 'element_id' (from 'ui') or 'x' and 'y' coordinates"))?
            as i32;
        let raw_y = args
            .get("y")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| anyhow!("Provide either 'element_id' (from 'ui') or 'x' and 'y' coordinates"))?
            as i32;
        let (x, y) = resolve_coords_from_args(args, raw_x, raw_y);
        click_point(x, y, button);
        Ok(json!({
            "ok": true,
            "action": if button == "hover" { "hover" } else { "click" },
            "x": x,
            "y": y,
            "button": button
        }))
    }

    fn mouse_drag(args: &Value) -> Result<Value> {
        let (x0, y0) = if let Some(id) = args.get("from_element").and_then(Value::as_u64) {
            let el = lookup_element(id as usize)?;
            (el.x, el.y)
        } else {
            let fx = args
                .get("from_x")
                .and_then(Value::as_i64)
                .ok_or_else(|| anyhow!("Provide 'from_element' or 'from_x'/'from_y'"))?
                as i32;
            let fy = args
                .get("from_y")
                .and_then(Value::as_i64)
                .ok_or_else(|| anyhow!("Provide 'from_element' or 'from_x'/'from_y'"))?
                as i32;
            resolve_coords_from_args(args, fx, fy)
        };

        let (x1, y1) = if let Some(id) = args.get("to_element").and_then(Value::as_u64) {
            let el = lookup_element(id as usize)?;
            (el.x, el.y)
        } else {
            let tx = args
                .get("to_x")
                .and_then(Value::as_i64)
                .ok_or_else(|| anyhow!("Provide 'to_element' or 'to_x'/'to_y'"))?
                as i32;
            let ty = args
                .get("to_y")
                .and_then(Value::as_i64)
                .ok_or_else(|| anyhow!("Provide 'to_element' or 'to_x'/'to_y'"))?
                as i32;
            resolve_coords_from_args(args, tx, ty)
        };

        let duration_ms = args
            .get("duration_ms")
            .and_then(Value::as_u64)
            .unwrap_or(220)
            .clamp(50, 2000);
        let steps = 12usize;
        let step_delay = Duration::from_millis((duration_ms / steps as u64).max(4));

        unsafe {
            SetCursorPos(x0, y0);
            thread::sleep(Duration::from_millis(25));
            mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
            thread::sleep(Duration::from_millis(25));
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                let cx = (x0 as f64 + (x1 - x0) as f64 * t).round() as i32;
                let cy = (y0 as f64 + (y1 - y0) as f64 * t).round() as i32;
                SetCursorPos(cx, cy);
                thread::sleep(step_delay);
            }
            mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
        }

        Ok(json!({
            "ok": true,
            "action": "drag",
            "from": [x0, y0],
            "to": [x1, y1],
            "duration_ms": duration_ms
        }))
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
        thread::sleep(Duration::from_millis(15));
        send_vk(vk, true);
    }

    fn send_vk_combo(vks: &[u16]) {
        let mods = &vks[..vks.len().saturating_sub(1)];
        for vk in mods {
            send_vk(*vk, false);
            thread::sleep(Duration::from_millis(15));
        }
        if let Some(last) = vks.last() {
            tap_vk(*last);
        }
        if !mods.is_empty() {
            thread::sleep(Duration::from_millis(15));
            for vk in mods.iter().rev() {
                send_vk(*vk, true);
                thread::sleep(Duration::from_millis(10));
            }
        }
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
        let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
        let repeat = args
            .get("repeat")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .clamp(1, 20) as usize;

        if text.is_empty() && key.is_empty() && !clear {
            return Err(anyhow!("Provide 'text', 'key', or 'clear=true'"));
        }

        let focused_element = if let Some(el_id) = args.get("element_id").and_then(Value::as_u64) {
            let el = lookup_element(el_id as usize)?;
            click_point(el.x, el.y, "left");
            thread::sleep(Duration::from_millis(70));
            Some(el.id)
        } else {
            None
        };

        if clear {
            send_vk_combo(&[VK_CONTROL, b'A' as u16]);
            thread::sleep(Duration::from_millis(25));
            tap_vk(VK_BACK);
            thread::sleep(Duration::from_millis(25));
        }

        if !text.is_empty() {
            type_unicode(text);
            if !key.is_empty() {
                thread::sleep(Duration::from_millis(45));
            }
        }

        if !key.is_empty() {
            let vks = parse_vk_combo(key)?;
            for i in 0..repeat {
                send_vk_combo(&vks);
                if i + 1 < repeat {
                    thread::sleep(Duration::from_millis(60));
                }
            }
        }

        Ok(json!({
            "ok": true,
            "action": "type",
            "element_id": focused_element,
            "cleared": clear,
            "typed_len": text.len(),
            "key": key,
            "repeat": repeat
        }))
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
