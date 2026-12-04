use anyhow::{anyhow, ensure, Result};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use serde_json::{json, Value};

pub fn dispatch(tool: &str, args: &Value) -> Result<Value> {
    let mut enigo = Enigo::new(&Settings::default())
        .map_err(|err| anyhow!("Input device unavailable: {err}"))?;
    match tool {
        "click" => click(&mut enigo, args),
        "type" => type_input(&mut enigo, args),
        "scroll" => scroll(&mut enigo, args),
        _ => Err(anyhow!("Unsupported input tool: {tool}")),
    }
}

fn click(enigo: &mut Enigo, args: &Value) -> Result<Value> {
    let x = args
        .get("x")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("Missing 'x' coordinate"))? as i32;
    let y = args
        .get("y")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("Missing 'y' coordinate"))? as i32;
    let button = args.get("button").and_then(Value::as_str).unwrap_or("left");

    enigo
        .move_mouse(x, y, Coordinate::Abs)
        .map_err(|err| anyhow!("Pointer move failed: {err}"))?;
    match button {
        "right" => {
            enigo
                .button(Button::Right, Direction::Click)
                .map_err(|err| anyhow!("Right click failed: {err}"))?;
        }
        "double" => {
            enigo
                .button(Button::Left, Direction::Click)
                .map_err(|err| anyhow!("Click failed: {err}"))?;
            enigo
                .button(Button::Left, Direction::Click)
                .map_err(|err| anyhow!("Double click failed: {err}"))?;
        }
        _ => {
            enigo
                .button(Button::Left, Direction::Click)
                .map_err(|err| anyhow!("Left click failed: {err}"))?;
        }
    }
    Ok(json!({ "ok": true, "x": x, "y": y, "button": button }))
}

fn type_input(enigo: &mut Enigo, args: &Value) -> Result<Value> {
    if let Some(text) = args.get("text").and_then(Value::as_str) {
        ensure!(!text.is_empty(), "Text cannot be empty");
        enigo
            .text(text)
            .map_err(|err| anyhow!("Typing failed: {err}"))?;
        return Ok(json!({ "ok": true, "typed_len": text.len() }));
    }
    if let Some(combo) = args.get("key").and_then(Value::as_str) {
        let keys = parse_combo(combo)?;
        for key in &keys[..keys.len().saturating_sub(1)] {
            enigo
                .key(*key, Direction::Press)
                .map_err(|err| anyhow!("Key press failed: {err}"))?;
        }
        if let Some(last) = keys.last() {
            enigo
                .key(*last, Direction::Click)
                .map_err(|err| anyhow!("Key click failed: {err}"))?;
        }
        for key in keys[..keys.len().saturating_sub(1)].iter().rev() {
            let _ = enigo.key(*key, Direction::Release);
        }
        return Ok(json!({ "ok": true, "key": combo }));
    }
    Err(anyhow!("Provide 'text' or 'key'"))
}

fn scroll(enigo: &mut Enigo, args: &Value) -> Result<Value> {
    let delta = args
        .get("delta")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("Missing 'delta'"))? as i32;
    if let (Some(x), Some(y)) = (
        args.get("x").and_then(Value::as_i64),
        args.get("y").and_then(Value::as_i64),
    ) {
        enigo
            .move_mouse(x as i32, y as i32, Coordinate::Abs)
            .map_err(|err| anyhow!("Pointer move failed: {err}"))?;
    }
    enigo
        .scroll(delta, Axis::Vertical)
        .map_err(|err| anyhow!("Scroll failed: {err}"))?;
    Ok(json!({ "ok": true, "delta": delta }))
}

pub fn parse_combo(combo: &str) -> Result<Vec<Key>> {
    let mut keys = Vec::new();
    for part in combo.split('+') {
        let token = part.trim().to_ascii_lowercase();
        let key = match token.as_str() {
            "ctrl" | "control" => Key::Control,
            "alt" | "option" => Key::Alt,
            "shift" => Key::Shift,
            "win" | "cmd" | "super" | "meta" => Key::Meta,
            "enter" | "return" => Key::Return,
            "tab" => Key::Tab,
            "esc" | "escape" => Key::Escape,
            "backspace" => Key::Backspace,
            "space" => Key::Space,
            "delete" | "del" => Key::Delete,
            "up" => Key::UpArrow,
            "down" => Key::DownArrow,
            "left" => Key::LeftArrow,
            "right" => Key::RightArrow,
            "f4" => Key::F4,
            s if s.chars().count() == 1 => {
                let ch = s.chars().next().unwrap();
                Key::Unicode(ch)
            }
            other => return Err(anyhow!("Unsupported key token: {other}")),
        };
        keys.push(key);
    }
    ensure!(!keys.is_empty(), "Key combo cannot be empty");
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::parse_combo;
    use enigo::Key;

    #[test]
    fn parses_key_combos() {
        assert_eq!(
            parse_combo("ctrl+c").unwrap(),
            vec![Key::Control, Key::Unicode('c')]
        );
        assert_eq!(parse_combo("alt+f4").unwrap(), vec![Key::Alt, Key::F4]);
        assert!(parse_combo("unknown_key").is_err());
    }
}
