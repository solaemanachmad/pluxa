use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, ensure, Result};
use arboard::Clipboard;
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};

pub const MAX_UNITS: usize = 65_536;

pub struct ClipboardModule {
    read: bool,
    write: bool,
}

impl ClipboardModule {
    pub fn from_env() -> Option<Self> {
        let read = std::env::var("PLUXA_CLIPBOARD_READ").as_deref() == Ok("1");
        let write = std::env::var("PLUXA_CLIPBOARD_WRITE").as_deref() == Ok("1");
        (read || write).then_some(Self { read, write })
    }
}

#[async_trait]
impl Module for ClipboardModule {
    fn name(&self) -> &'static str {
        proto::frame::CLIPBOARD_OPT_IN_MODULE
    }

    fn tools(&self) -> Vec<ToolSpec> {
        let mut properties = json!({ "device": { "type": "string" } });
        if self.write {
            properties["text"] = json!({ "type": "string", "maxLength": MAX_UNITS });
        }
        let mut schema = json!({ "type": "object", "properties": properties });
        if !self.read {
            schema["required"] = json!(["text"]);
        }
        let description = match (self.read, self.write) {
            (true, true) => "Read the OS clipboard, or supply text to replace it.",
            (true, false) => "Read the OS clipboard.",
            _ => "Replace the OS clipboard with the supplied text.",
        };
        vec![ToolSpec {
            name: "clip".into(),
            description: description.into(),
            input_schema: schema,
            annotations: None,
        }]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        guard.ensure_full_allowed()?;
        ensure!(tool == "clip" && args.is_object(), "Invalid clipboard request");
        let text = match args.get("text") {
            Some(value) => {
                ensure!(self.write, "Clipboard write is disabled on this agent");
                let text = value
                    .as_str()
                    .ok_or_else(|| anyhow!("Clipboard text must be a string"))?
                    .to_owned();
                ensure!(!text.contains('\0'), "Clipboard text cannot contain null characters");
                ensure!(
                    text.encode_utf16().count() <= MAX_UNITS,
                    "Clipboard text exceeds 65536 UTF-16 code units"
                );
                Some(text)
            }
            None => {
                ensure!(self.read, "Clipboard read is disabled on this agent");
                None
            }
        };
        tokio::task::spawn_blocking(move || run(text)).await?
    }
}

fn run(text: Option<String>) -> Result<Value> {
    let mut board = Clipboard::new().map_err(|e| anyhow!("Clipboard unavailable: {e}"))?;
    match text {
        Some(next) => {
            let units = next.encode_utf16().count();
            board
                .set_text(next)
                .map_err(|e| anyhow!("Clipboard write failed: {e}"))?;
            Ok(json!({ "ok": true, "units": units }))
        }
        None => {
            let content = match board.get_text() {
                Ok(val) => val,
                Err(arboard::Error::ContentNotAvailable) => String::new(),
                Err(err) => return Err(anyhow!("Clipboard read failed: {err}")),
            };
            let units = content.encode_utf16().count();
            ensure!(
                units <= MAX_UNITS,
                "Clipboard text exceeds 65536 UTF-16 code units"
            );
            Ok(json!({ "text": content, "units": units }))
        }
    }
}
