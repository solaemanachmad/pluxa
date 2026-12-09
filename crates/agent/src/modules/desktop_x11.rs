use crate::{guard::Guard, modules::Module};
use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use data_encoding::BASE64;
use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, RgbImage};
use proto::ToolSpec;
use serde_json::{json, Value};
use x11rb::{
    connection::Connection,
    protocol::xproto::{
        Atom, AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, ImageFormat, ImageOrder,
        InputFocus, MapState,
    },
    rust_connection::RustConnection,
};

pub struct DesktopModule;

pub fn available() -> bool {
    let local_display = std::env::var("DISPLAY")
        .is_ok_and(|display| display.starts_with(':') || display.starts_with("unix:"));
    local_display
        && std::env::var_os("WAYLAND_DISPLAY").is_none()
        && !std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind.eq_ignore_ascii_case("wayland"))
}

#[async_trait]
impl Module for DesktopModule {
    fn name(&self) -> &'static str {
        "desktop"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "screen".into(),
                description:
                    "Capture the local X11 screen or an explicitly selected visible X11 window."
                        .into(),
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
                name: "desktop_focus".into(),
                description: "Request focus for a visible window on the local X11 display.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": { "device": { "type": "string" }, "window_id": { "type": "string" } },
                    "required": ["window_id"]
                }),
                annotations: None,
            },
            ToolSpec {
                name: "desktop_windows".into(),
                description:
                    "List viewable top-level windows on the authenticated local X11 display.".into(),
                input_schema: json!({ "type": "object", "properties": { "device": { "type": "string" } } }),
                annotations: None,
            },
            ToolSpec {
                name: "click".into(),
                description: "Move mouse to (x, y) and click on the X11 display (requires full mode).".into(),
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
                description: "Type text or press a keyboard shortcut on the X11 display (requires full mode).".into(),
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
                description: "Scroll the mouse wheel up or down on the X11 display (requires full mode).".into(),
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
        ]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;
        ensure!(available(), "A local X11 display is required");
        let tool = tool.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Value> {
            if matches!(tool.as_str(), "click" | "type" | "scroll") {
                return crate::modules::input::dispatch(&tool, &args);
            }
            let (display, screen) = x11rb::connect(None)?;
            let root = display.setup().roots[screen].root;
            match tool.as_str() {
                "screen" => capture(&display, root, &args),
                "desktop_windows" => list_windows(&display, root),
                "desktop_focus" => focus(&display, root, &args),
                _ => Err(anyhow!(
                    "Desktop capability is unavailable on this platform"
                )),
            }
        })
        .await?
    }
}

fn atom(display: &RustConnection, name: &[u8]) -> Result<Atom> {
    Ok(display.intern_atom(true, name)?.reply()?.atom)
}

fn list_windows(display: &RustConnection, root: u32) -> Result<Value> {
    let title_atom = atom(display, b"_NET_WM_NAME")?;
    let clients_atom = atom(display, b"_NET_CLIENT_LIST")?;
    let managed = if clients_atom == 0 {
        Vec::new()
    } else {
        let property = display
            .get_property(false, root, clients_atom, AtomEnum::WINDOW, 0, 256)?
            .reply()?;
        property
            .value32()
            .map(|values| values.collect())
            .unwrap_or_default()
    };
    let candidates = if managed.is_empty() {
        display.query_tree(root)?.reply()?.children
    } else {
        managed
    };
    let windows: Vec<Value> = candidates
        .into_iter()
        .take(256)
        .filter_map(|window| {
            let attributes = display.get_window_attributes(window).ok()?.reply().ok()?;
            if attributes.map_state != MapState::VIEWABLE {
                return None;
            }
            let mut title = Vec::new();
            if title_atom != 0 {
                title = display
                    .get_property(false, window, title_atom, AtomEnum::ANY, 0, 128)
                    .ok()?
                    .reply()
                    .ok()?
                    .value;
            }
            if title.is_empty() {
                title = display
                    .get_property(false, window, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 128)
                    .ok()?
                    .reply()
                    .ok()?
                    .value;
            }
            if title.is_empty() {
                return None;
            }
            let geometry = display.get_geometry(window).ok()?.reply().ok()?;
            let origin = display
                .translate_coordinates(window, root, 0, 0)
                .ok()?
                .reply()
                .ok()?;
            Some(json!({
                "window_id": format!("{window:x}"),
                "title": String::from_utf8_lossy(&title),
                "bounds": {
                    "left": origin.dst_x, "top": origin.dst_y,
                    "right": i32::from(origin.dst_x) + i32::from(geometry.width),
                    "bottom": i32::from(origin.dst_y) + i32::from(geometry.height)
                }
            }))
        })
        .collect();
    Ok(json!({ "windows": windows }))
}

fn focus(display: &RustConnection, root: u32, args: &Value) -> Result<Value> {
    let id = args
        .get("window_id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Window ID is required"))?;
    let window = u32::from_str_radix(id, 16)?;
    let attrs = display.get_window_attributes(window)?.reply()?;
    let geometry = display.get_geometry(window)?.reply()?;
    ensure!(
        attrs.map_state == MapState::VIEWABLE && geometry.root == root && window != root,
        "Window is not viewable on this X11 screen"
    );
    let wm = atom(display, b"_NET_SUPPORTING_WM_CHECK")?;
    let has_manager = wm != 0
        && display
            .get_property(false, root, wm, AtomEnum::WINDOW, 0, 1)?
            .reply()?
            .value32()
            .and_then(|mut values| values.next())
            .is_some_and(|id| id != 0);
    if has_manager {
        let active = atom(display, b"_NET_ACTIVE_WINDOW")?;
        ensure!(
            active != 0,
            "The X11 window manager has no active-window protocol"
        );
        let event = ClientMessageEvent::new(32, window, active, [1, 0, 0, 0, 0]);
        display
            .send_event(
                false,
                root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            )?
            .check()?;
        for _ in 0..5 {
            let property = display
                .get_property(false, root, active, AtomEnum::WINDOW, 0, 1)?
                .reply()?;
            if property.value32().and_then(|mut value| value.next()) == Some(window) {
                return Ok(json!({ "focused": true, "window_id": id }));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        return Err(anyhow!("The X11 window manager did not grant focus"));
    }
    display
        .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)?
        .check()?;
    ensure!(
        display.get_input_focus()?.reply()?.focus == window,
        "The X11 display did not grant focus"
    );
    Ok(json!({ "focused": true, "window_id": id }))
}

fn channel(pixel: u32, mask: u32) -> u8 {
    let shift = mask.trailing_zeros();
    let max = mask >> shift;
    (u64::from((pixel & mask) >> shift) * 255 / u64::from(max)) as u8
}

fn capture(display: &RustConnection, root: u32, args: &Value) -> Result<Value> {
    let window = if let Some(id) = args.get("window_id") {
        u32::from_str_radix(
            id.as_str()
                .ok_or_else(|| anyhow!("Invalid X11 window ID"))?,
            16,
        )?
    } else {
        root
    };
    let attrs = display.get_window_attributes(window)?.reply()?;
    let geometry = display.get_geometry(window)?.reply()?;
    ensure!(
        attrs.map_state == MapState::VIEWABLE && geometry.root == root,
        "Window is not viewable on this X11 screen"
    );
    let (width, height) = (usize::from(geometry.width), usize::from(geometry.height));
    ensure!(
        width > 0 && height > 0 && width * height <= 16_777_216,
        "X11 capture dimensions exceed the limit"
    );

    let setup = display.setup();
    let visual = setup
        .roots
        .iter()
        .find(|screen| screen.root == root)
        .and_then(|screen| {
            screen
                .allowed_depths
                .iter()
                .flat_map(|depth| &depth.visuals)
                .find(|visual| visual.visual_id == attrs.visual)
        })
        .ok_or_else(|| anyhow!("X11 visual is unavailable"))?;
    ensure!(
        visual.red_mask != 0 && visual.green_mask != 0 && visual.blue_mask != 0,
        "Indexed X11 visuals are unsupported"
    );
    let format = setup
        .pixmap_formats
        .iter()
        .find(|format| format.depth == geometry.depth)
        .ok_or_else(|| anyhow!("X11 pixel format is unavailable"))?;
    ensure!(
        matches!(format.bits_per_pixel, 16 | 24 | 32) && matches!(format.scanline_pad, 8 | 16 | 32),
        "Unsupported X11 pixel layout"
    );

    let reply = display
        .get_image(
            ImageFormat::Z_PIXMAP,
            window,
            0,
            0,
            geometry.width,
            geometry.height,
            u32::MAX,
        )?
        .reply()?;
    let pixel_bytes = usize::from(format.bits_per_pixel) / 8;
    let pad_bytes = usize::from(format.scanline_pad) / 8;
    let stride = (width * pixel_bytes).div_ceil(pad_bytes) * pad_bytes;
    ensure!(reply.data.len() >= stride * height, "Incomplete X11 image");
    let mut rgb = Vec::with_capacity(width * height * 3);
    for row in reply.data.chunks_exact(stride).take(height) {
        for bytes in row[..width * pixel_bytes].chunks_exact(pixel_bytes) {
            let mut pixel = [0; 4];
            let value = if setup.image_byte_order == ImageOrder::LSB_FIRST {
                pixel[..pixel_bytes].copy_from_slice(bytes);
                u32::from_le_bytes(pixel)
            } else {
                pixel[4 - pixel_bytes..].copy_from_slice(bytes);
                u32::from_be_bytes(pixel)
            };
            rgb.extend([
                channel(value, visual.red_mask),
                channel(value, visual.green_mask),
                channel(value, visual.blue_mask),
            ]);
        }
    }
    let image = RgbImage::from_raw(width as u32, height as u32, rgb)
        .ok_or_else(|| anyhow!("Invalid X11 image size"))?;
    let max_width = args
        .get("width")
        .and_then(Value::as_u64)
        .unwrap_or(1280)
        .clamp(64, 2048) as u32;
    let image = if image.width() > max_width {
        let scaled_height = (image.height() * max_width / image.width()).max(1);
        image::imageops::resize(&image, max_width, scaled_height, FilterType::Triangle)
    } else {
        image
    };
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 75).encode_image(&image)?;
    Ok(json!({
        "image_base64": BASE64.encode(&jpeg), "mime_type": "image/jpeg",
        "width": width, "height": height,
        "scaled_width": image.width(), "scaled_height": image.height()
    }))
}
