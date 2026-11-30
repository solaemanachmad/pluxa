use crate::AppState;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use proto::{JsonRpcRequest, JsonRpcResponse, ToolResult, ToolSpec};
use serde_json::{json, Value};

fn check_bearer(headers: &HeaderMap, state: &AppState) -> bool {
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        let token = auth.strip_prefix("Bearer ").unwrap_or(auth).trim();
        if token == state.config.master_token {
            return true;
        }
    }
    if let Some(key) = headers
        .get("x-pluxa-token")
        .or_else(|| headers.get("x-synapse-token"))
        .or_else(|| headers.get("x-nexus-token"))
        .and_then(|v| v.to_str().ok())
    {
        if key.trim() == state.config.master_token {
            return true;
        }
    }
    false
}

/// Streamable HTTP JSON-RPC 2.0 MCP Endpoint (`POST /mcp`).
/// Compatible with Claude, ChatGPT, WorkBuddy, Cursor, Gemini CLI, Qwen-Agent, OpenWebUI.
pub async fn mcp_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> (StatusCode, Json<JsonRpcResponse>) {
    if !check_bearer(&headers, &state) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(JsonRpcResponse::err(
                req.id,
                -32001,
                "Unauthorized: Provide valid Bearer token or X-Nexus-Token header.",
            )),
        );
    }

    let id = req.id.clone();
    match req.method.as_str() {
        "initialize" => {
            let result = json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": true }
                },
                "serverInfo": {
                    "name": "pluxa-hub",
                    "version": "0.1.0"
                }
            });
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, result)))
        }
        "notifications/initialized" => (StatusCode::OK, Json(JsonRpcResponse::ok(id, json!({})))),
        "tools/list" => {
            let mut tools = vec![
                ToolSpec {
                    name: "list_devices".to_string(),
                    description: "List all online paired PCs/containers connected to this Nexus Hub, including their OS, access mode (readonly/workspace/full), workspace root, and enabled modules.".to_string(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {}
                    }),
                },
                ToolSpec {
                    name: "transfer_file".to_string(),
                    description: "Transfer a file directly from one connected PC (source_device) to another connected PC (target_device) through the Hub.".to_string(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "source_device": { "type": "string", "description": "Source PC device_id" },
                            "source_path": { "type": "string", "description": "File path on source PC" },
                            "target_device": { "type": "string", "description": "Destination PC device_id" },
                            "target_path": { "type": "string", "description": "File path on destination PC" }
                        },
                        "required": ["source_device", "source_path", "target_device", "target_path"]
                    }),
                },
            ];

            // Aggregate dynamic tools exposed by connected PC agents
            let devices = state.registry.list_devices().await;
            let mut seen = std::collections::HashSet::new();
            seen.insert("list_devices".to_string());
            seen.insert("transfer_file".to_string());

            for dev in devices {
                for t in dev.tools {
                    if seen.insert(t.name.clone()) {
                        tools.push(t);
                    }
                }
            }

            (
                StatusCode::OK,
                Json(JsonRpcResponse::ok(id, json!({ "tools": tools }))),
            )
        }
        "tools/call" => {
            let params = req.params.unwrap_or_else(|| json!({}));
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

            let tool_result = dispatch_tool(&state, name, args).await;
            let val = serde_json::to_value(tool_result).unwrap_or_else(|_| json!({}));
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, val)))
        }
        other => (
            StatusCode::OK,
            Json(JsonRpcResponse::err(
                id,
                -32601,
                format!("Method not found: {}", other),
            )),
        ),
    }
}

async fn dispatch_tool(state: &AppState, name: &str, args: Value) -> ToolResult {
    match name {
        "list_devices" => {
            let devices = state.registry.list_devices().await;
            let summary: Vec<Value> = devices
                .into_iter()
                .map(|d| {
                    json!({
                        "device_id": d.device_id,
                        "os": d.os,
                        "arch": d.arch,
                        "hostname": d.hostname,
                        "mode": d.mode,
                        "workspace": d.workspace,
                        "container": d.container,
                        "modules": d.modules,
                    })
                })
                .collect();
            ToolResult::text(
                serde_json::to_string_pretty(&summary).unwrap_or_else(|_| "[]".to_string()),
            )
        }
        "transfer_file" => {
            let src_dev = args
                .get("source_device")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let src_path = args
                .get("source_path")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let dst_dev = args
                .get("target_device")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let dst_path = args
                .get("target_path")
                .and_then(|v| v.as_str())
                .unwrap_or_default();

            if src_dev.is_empty() || dst_dev.is_empty() {
                return ToolResult::error("source_device and target_device are required");
            }

            // 1. Read content from source_device
            let read_res = state
                .registry
                .invoke_on_device(src_dev, "fs_read", json!({ "path": src_path }), 30)
                .await;
            let content = match read_res {
                Ok((true, data)) => data
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                Ok((false, err)) => {
                    return ToolResult::error(format!("Failed reading from '{}': {}", src_dev, err))
                }
                Err(e) => return ToolResult::error(e.to_string()),
            };

            // 2. Write content to target_device
            let write_res = state
                .registry
                .invoke_on_device(
                    dst_dev,
                    "fs_write",
                    json!({ "path": dst_path, "content": content }),
                    30,
                )
                .await;

            match write_res {
                Ok((true, _)) => ToolResult::text(format!(
                    "Transferred '{}' ({}) -> '{}' ({}) ({} bytes)",
                    src_path,
                    src_dev,
                    dst_path,
                    dst_dev,
                    content.len()
                )),
                Ok((false, err)) => {
                    ToolResult::error(format!("Failed writing to '{}': {}", dst_dev, err))
                }
                Err(e) => ToolResult::error(e.to_string()),
            }
        }
        tool_name => {
            // Forward to target device specified in `args.device`
            let device_id = match args.get("device").and_then(|v| v.as_str()) {
                Some(d) if !d.is_empty() => d.to_string(),
                _ => {
                    // If only 1 PC is connected, auto-select it for convenience!
                    let list = state.registry.list_devices().await;
                    if list.len() == 1 {
                        list[0].device_id.clone()
                    } else {
                        return ToolResult::error(
                            "Multiple or zero PCs connected. Please specify the 'device' parameter (call 'list_devices' first).",
                        );
                    }
                }
            };

            match state
                .registry
                .invoke_on_device(&device_id, tool_name, args, 60)
                .await
            {
                Ok((true, data)) => ToolResult::text(
                    serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string()),
                ),
                Ok((false, err)) => ToolResult::error(format!(
                    "[{}] Error: {}",
                    device_id,
                    serde_json::to_string_pretty(&err).unwrap_or_else(|_| err.to_string())
                )),
                Err(e) => ToolResult::error(e.to_string()),
            }
        }
    }
}
