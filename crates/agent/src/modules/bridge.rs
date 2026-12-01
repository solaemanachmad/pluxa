use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use proto::ToolSpec;
use serde_json::{json, Value};

/// Extensible Bridge Module for custom desktop, service, or hardware integrations.
pub struct BridgeModule;

#[async_trait]
impl Module for BridgeModule {
    fn name(&self) -> &'static str {
        "bridge"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "bridge".to_string(),
            description: "Check available local plugin modules and custom runtime integrations on the target machine.".to_string(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "device": { "type": "string", "description": "Target machine name or ID" }
                }
            }),
            annotations: None,
        }]
    }

    async fn execute(&self, tool: &str, _args: Value, guard: &Guard) -> Result<Value> {
        match tool {
            "bridge" | "bridge_status" => Ok(json!({
                "status": "ready",
                "workspace": guard.workspace.display().to_string(),
                "extensible": true,
                "hint": "Add custom plugin modules by implementing the Module trait in crates/agent/src/modules/."
            })),
            other => Err(anyhow!("Unknown bridge tool: {}", other)),
        }
    }
}
