use anyhow::Result;
use data_encoding::BASE64;
use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Screen-space geometry of the most recent screenshot capture, including crop origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureTransform {
    pub origin_x: i32,
    pub origin_y: i32,
    pub native_w: i32,
    pub native_h: i32,
    pub scaled_w: i32,
    pub scaled_h: i32,
}

/// Interactive desktop UI element extracted via OS Accessibility / UI Automation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiElement {
    pub id: usize,
    pub role: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Native screen bounding rectangle: [left, top, right, bottom].
    pub rect: [i32; 4],
    /// Native screen center coordinates ready for mouse click.
    pub x: i32,
    pub y: i32,
}

/// Converts coordinates from screenshot image space (including cropped window captures)
/// into native physical screen coordinates.
pub fn resolve_screen_coords_with_origin(
    x: i32,
    y: i32,
    coord_space: &str,
    explicit_img: Option<(i32, i32)>,
    last_capture: Option<CaptureTransform>,
    native_fallback: (i32, i32),
) -> (i32, i32) {
    if coord_space.eq_ignore_ascii_case("image") || explicit_img.is_some() {
        let (ox, oy, nw, nh, iw, ih) = match (explicit_img, last_capture) {
            (Some((iw, ih)), Some(cap)) if iw > 0 && ih > 0 => {
                (cap.origin_x, cap.origin_y, cap.native_w, cap.native_h, iw, ih)
            }
            (Some((iw, ih)), None) if iw > 0 && ih > 0 => {
                (0, 0, native_fallback.0, native_fallback.1, iw, ih)
            }
            (None, Some(cap)) if cap.scaled_w > 0 && cap.scaled_h > 0 => (
                cap.origin_x,
                cap.origin_y,
                cap.native_w,
                cap.native_h,
                cap.scaled_w,
                cap.scaled_h,
            ),
            _ => return (x, y),
        };
        let dx = ((x as f64) * (nw as f64) / (iw as f64)).round() as i32;
        let dy = ((y as f64) * (nh as f64) / (ih as f64)).round() as i32;
        let sx = (ox + dx).clamp(ox, ox + nw.saturating_sub(1));
        let sy = (oy + dy).clamp(oy, oy + nh.saturating_sub(1));
        return (sx, sy);
    }
    (x, y)
}

/// Encodes a PowerShell script as UTF-16LE Base64 for `-EncodedCommand`.
pub fn encode_utf16le_base64(script: &str) -> String {
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    BASE64.encode(&bytes)
}

/// Parses UIA JSON returned by PowerShell (`ConvertTo-Json` may emit a single object or an array),
/// filters invalid/empty rects and optional substring filters, and assigns sequential 1-based IDs.
pub fn parse_uia_elements_json(
    raw: &str,
    max_elements: usize,
    filter: Option<&str>,
) -> Result<Vec<UiElement>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }

    let parsed: Value = serde_json::from_str(trimmed)?;
    let items: Vec<&Value> = match &parsed {
        Value::Array(arr) => arr.iter().collect(),
        Value::Object(_) => vec![&parsed],
        _ => Vec::new(),
    };

    let needle = filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());

    let mut out = Vec::new();
    for item in items {
        if out.len() >= max_elements {
            break;
        }
        let role = item
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("Control")
            .trim()
            .to_string();
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .chars()
            .take(160)
            .collect::<String>();
        let value = item
            .get("value")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(160).collect::<String>());

        let Some(rect_arr) = item.get("rect").and_then(Value::as_array) else {
            continue;
        };
        if rect_arr.len() != 4 {
            continue;
        }
        let l = rect_arr[0].as_i64().unwrap_or(0) as i32;
        let t = rect_arr[1].as_i64().unwrap_or(0) as i32;
        let r = rect_arr[2].as_i64().unwrap_or(0) as i32;
        let b = rect_arr[3].as_i64().unwrap_or(0) as i32;
        if r - l < 4 || b - t < 4 {
            continue;
        }

        if let Some(ref q) = needle {
            let hit_name = name.to_ascii_lowercase().contains(q);
            let hit_role = role.to_ascii_lowercase().contains(q);
            let hit_val = value
                .as_deref()
                .is_some_and(|v| v.to_ascii_lowercase().contains(q));
            if !hit_name && !hit_role && !hit_val {
                continue;
            }
        }

        let id = out.len() + 1;
        out.push(UiElement {
            id,
            role,
            name,
            value,
            rect: [l, t, r, b],
            x: l + (r - l) / 2,
            y: t + (b - t) / 2,
        });
    }

    Ok(out)
}

/// 5x7 crisp bitmap glyphs for ASCII digits '0'-'9'. Each row uses the low 5 bits (MSB left).
const DIGIT_GLYPHS: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110], // 0
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110], // 1
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111], // 2
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110], // 3
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010], // 4
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110], // 5
    [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110], // 6
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000], // 7
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110], // 8
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100], // 9
];

fn role_color(role: &str) -> Rgb<u8> {
    match role.to_ascii_lowercase().as_str() {
        "button" | "splitbutton" => Rgb([220, 38, 38]),       // crimson red
        "hyperlink" | "link" => Rgb([37, 99, 235]),           // royal blue
        "edit" | "document" | "combobox" => Rgb([5, 150, 105]), // emerald green
        "tabitem" | "menuitem" => Rgb([217, 119, 6]),         // amber orange
        "checkbox" | "radiobutton" => Rgb([147, 51, 234]),    // purple
        _ => Rgb([14, 116, 144]),                             // teal
    }
}

fn fill_rect(img: &mut RgbImage, x0: i32, y0: i32, x1: i32, y1: i32, color: Rgb<u8>) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let sx = x0.clamp(0, w);
    let ex = x1.clamp(0, w);
    let sy = y0.clamp(0, h);
    let ey = y1.clamp(0, h);
    for py in sy..ey {
        for px in sx..ex {
            img.put_pixel(px as u32, py as u32, color);
        }
    }
}

fn draw_box_outline(
    img: &mut RgbImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    thickness: i32,
    color: Rgb<u8>,
) {
    fill_rect(img, x0, y0, x1, y0 + thickness, color);
    fill_rect(img, x0, y1 - thickness, x1, y1, color);
    fill_rect(img, x0, y0, x0 + thickness, y1, color);
    fill_rect(img, x1 - thickness, y0, x1, y1, color);
}

fn draw_number_badge(img: &mut RgbImage, num: usize, anchor_x: i32, anchor_y: i32, bg: Rgb<u8>) {
    let text = num.to_string();
    let scale = 2i32;
    let char_w = 5 * scale;
    let char_h = 7 * scale;
    let gap = 2i32;
    let pad_x = 4i32;
    let pad_y = 3i32;

    let digits = text.len() as i32;
    let badge_w = pad_x * 2 + digits * char_w + (digits - 1).max(0) * gap;
    let badge_h = pad_y * 2 + char_h;

    let (img_w, img_h) = (img.width() as i32, img.height() as i32);
    let bx = anchor_x.clamp(0, (img_w - badge_w).max(0));
    let by = anchor_y.clamp(0, (img_h - badge_h).max(0));

    // 1px dark border + colored badge fill for high contrast over any UI background
    fill_rect(
        img,
        bx - 1,
        by - 1,
        bx + badge_w + 1,
        by + badge_h + 1,
        Rgb([15, 23, 42]),
    );
    fill_rect(img, bx, by, bx + badge_w, by + badge_h, bg);

    let fg = Rgb([255, 255, 255]);
    for (idx, ch) in text.bytes().enumerate() {
        if !ch.is_ascii_digit() {
            continue;
        }
        let glyph = DIGIT_GLYPHS[(ch - b'0') as usize];
        let gx = bx + pad_x + (idx as i32) * (char_w + gap);
        let gy = by + pad_y;
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if (bits & (1 << (4 - col))) != 0 {
                    let px = gx + (col as i32) * scale;
                    let py = gy + (row as i32) * scale;
                    fill_rect(img, px, py, px + scale, py + scale, fg);
                }
            }
        }
    }
}

/// Draws Set-of-Mark (SoM) bounding boxes and numbered badges onto a captured screenshot.
pub fn annotate_som(img: &mut RgbImage, elements: &[UiElement], cap: CaptureTransform) {
    if cap.native_w <= 0 || cap.native_h <= 0 || cap.scaled_w <= 0 || cap.scaled_h <= 0 {
        return;
    }
    let sx = cap.scaled_w as f64 / cap.native_w as f64;
    let sy = cap.scaled_h as f64 / cap.native_h as f64;
    let (img_w, img_h) = (img.width() as i32, img.height() as i32);

    // Pass 1: draw all box outlines first so badges drawn in pass 2 stay cleanly on top.
    for el in elements {
        let x0 = (((el.rect[0] - cap.origin_x) as f64) * sx).round() as i32;
        let y0 = (((el.rect[1] - cap.origin_y) as f64) * sy).round() as i32;
        let x1 = (((el.rect[2] - cap.origin_x) as f64) * sx).round() as i32;
        let y1 = (((el.rect[3] - cap.origin_y) as f64) * sy).round() as i32;
        if x1 <= 0 || y1 <= 0 || x0 >= img_w || y0 >= img_h {
            continue;
        }
        draw_box_outline(
            img,
            x0.clamp(0, img_w),
            y0.clamp(0, img_h),
            x1.clamp(0, img_w),
            y1.clamp(0, img_h),
            2,
            role_color(&el.role),
        );
    }

    // Pass 2: draw crisp numbered badges.
    for el in elements {
        let x0 = (((el.rect[0] - cap.origin_x) as f64) * sx).round() as i32;
        let y0 = (((el.rect[1] - cap.origin_y) as f64) * sy).round() as i32;
        let x1 = (((el.rect[2] - cap.origin_x) as f64) * sx).round() as i32;
        let y1 = (((el.rect[3] - cap.origin_y) as f64) * sy).round() as i32;
        if x1 <= 0 || y1 <= 0 || x0 >= img_w || y0 >= img_h {
            continue;
        }
        draw_number_badge(img, el.id, x0, y0, role_color(&el.role));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_cropped_window_image_coordinates() {
        let cap = CaptureTransform {
            origin_x: 200,
            origin_y: 100,
            native_w: 1000,
            native_h: 800,
            scaled_w: 500,
            scaled_h: 400,
        };
        let (x, y) = resolve_screen_coords_with_origin(250, 200, "image", None, Some(cap), (1920, 1080));
        assert_eq!((x, y), (700, 500));

        let (sx, sy) = resolve_screen_coords_with_origin(250, 200, "screen", None, Some(cap), (1920, 1080));
        assert_eq!((sx, sy), (250, 200));
    }

    #[test]
    fn parses_single_and_array_uia_json_with_filter() {
        let single = r#"{"role":"Button","name":"Save As","value":"","rect":[10,20,110,60]}"#;
        let items = parse_uia_elements_json(single, 50, None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 1);
        assert_eq!((items[0].x, items[0].y), (60, 40));

        let array = r#"[
            {"role":"Button","name":"Cancel","rect":[0,0,50,30]},
            {"role":"Hyperlink","name":"Panduan Hibah.pdf","rect":[100,200,300,230]},
            {"role":"Button","name":"Tiny","rect":[5,5,6,6]}
        ]"#;
        let filtered = parse_uia_elements_json(array, 50, Some("pdf")).unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, 1);
        assert_eq!(filtered[0].name, "Panduan Hibah.pdf");
    }

    #[test]
    fn annotates_som_boxes_and_badges_safely() {
        let mut img = RgbImage::from_pixel(320, 200, Rgb([240, 240, 240]));
        let cap = CaptureTransform {
            origin_x: 0,
            origin_y: 0,
            native_w: 640,
            native_h: 400,
            scaled_w: 320,
            scaled_h: 200,
        };
        let elements = vec![
            UiElement {
                id: 1,
                role: "Button".into(),
                name: "Save".into(),
                value: None,
                rect: [20, 20, 120, 80],
                x: 70,
                y: 50,
            },
            UiElement {
                id: 12,
                role: "Hyperlink".into(),
                name: "Edge Clipped".into(),
                value: None,
                rect: [600, 380, 700, 440],
                x: 650,
                y: 410,
            },
        ];
        annotate_som(&mut img, &elements, cap);
        // Verify top-left badge pixel was painted (not original white-grey background)
        assert_ne!(*img.get_pixel(12, 12), Rgb([240, 240, 240]));
    }

    #[test]
    fn encodes_powershell_utf16le_base64() {
        assert_eq!(encode_utf16le_base64("hi"), "aABpAA==");
    }
}
