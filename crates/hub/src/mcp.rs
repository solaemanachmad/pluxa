use crate::auth::{self, AuthPrincipal};
use crate::ext;
use crate::AppState;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use proto::{JsonRpcRequest, JsonRpcResponse, ToolResult, ToolSpec};
use serde_json::{json, Value};
use std::time::Instant;

fn default_annotations(name: &str) -> Value {
    match name {
        "devices" | "info" | "files" | "read" | "screen" => json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }),
        "write" | "transfer" | "clip" => json!({
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }),
        _ => json!({
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": false,
            "openWorldHint": false
        }),
    }
}

/// Streamable HTTP JSON-RPC 2.0 MCP Endpoint (`POST /mcp`).
/// Returns RFC 9728 `WWW-Authenticate` header on 401 so ChatGPT Web & Claude.ai Web
/// automatically launch the Pluxa OAuth 2.0 + PKCE Email login flow!
pub async fn mcp_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_mcp_principal(&headers, &state.db, &state.config.master_token).await
    else {
        let challenge = format!(
            "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
            state.config.public_url
        );
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, challenge)],
            Json(JsonRpcResponse::err(
                req.id,
                -32001,
                "Unauthorized: Sign in via OAuth 2.0 or provide a valid Bearer token.",
            )),
        )
            .into_response();
    };

    let id = req.id.clone();
    match req.method.as_str() {
        "initialize" => {
            let result = json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {
                    "tools": { "listChanged": true }
                },
                "serverInfo": {
                    "name": "pluxa",
                    "title": "Pluxa",
                    "version": "0.2.0",
                    "description": "Self-hosted multi-device MCP control plane for files, terminal, desktop automation, and pluggable extensions.",
                    "websiteUrl": state.config.public_url
                },
                "instructions": "Use Pluxa to manage connected machines. Call 'devices' first to list online machines, then use 'info', 'files', 'read', 'write', 'run', 'transfer', or desktop tools ('screen', 'click', 'type', 'scroll', 'open', 'clip')."
            });
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, result))).into_response()
        }
        "notifications/initialized" => {
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, json!({})))).into_response()
        }
        "tools/list" => {
            let mut tools = vec![
                ToolSpec {
                    name: "devices".to_string(),
                    description: "List all online machines and containers belonging to your Pluxa account.".to_string(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {}
                    }),
                    annotations: Some(default_annotations("devices")),
                },
                ToolSpec {
                    name: "transfer".to_string(),
                    description: "Transfer a file directly from one connected machine to another.".to_string(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "from": { "type": "string", "description": "Source machine name or ID" },
                            "source": { "type": "string", "description": "File path on source machine" },
                            "to": { "type": "string", "description": "Destination machine name or ID" },
                            "target": { "type": "string", "description": "File path on destination machine" }
                        },
                        "required": ["from", "source", "to", "target"]
                    }),
                    annotations: Some(default_annotations("transfer")),
                },
            ];

            let devices = state
                .registry
                .list_devices_for(&principal.user_id, principal.is_admin())
                .await;
            let mut seen = std::collections::HashSet::new();
            seen.insert("devices".to_string());
            seen.insert("transfer".to_string());

            for dev in devices {
                for mut t in dev.tools {
                    // Normalize legacy agent names to clean single-word names
                    t.name = match t.name.as_str() {
                        "fs_list" => "files".to_string(),
                        "fs_read" => "read".to_string(),
                        "fs_write" => "write".to_string(),
                        "shell_exec" => "run".to_string(),
                        "sys_info" => "info".to_string(),
                        _ => t.name,
                    };
                    if t.annotations.is_none() {
                        t.annotations = Some(default_annotations(&t.name));
                    }
                    if seen.insert(t.name.clone()) {
                        tools.push(t);
                    }
                }
            }

            // Federate tools from enabled Pluxa Extensions (`<slug>-<tool>`)
            if let Ok(exts) = state.db.list_extensions().await {
                for e in exts.into_iter().filter(|e| e.enabled) {
                    if let Ok(remote_tools) = ext::list_remote_tools(&e).await {
                        for t in remote_tools {
                            if seen.insert(t.name.clone()) {
                                tools.push(t);
                            }
                        }
                    }
                }
            }

            (
                StatusCode::OK,
                Json(JsonRpcResponse::ok(id, json!({ "tools": tools }))),
            )
                .into_response()
        }
        "tools/call" => {
            let params = req.params.unwrap_or_else(|| json!({}));
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

            let tool_result = dispatch_tool(&state, &principal, name, args).await;
            let val = serde_json::to_value(tool_result).unwrap_or_else(|_| json!({}));
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, val))).into_response()
        }
        other => (
            StatusCode::OK,
            Json(JsonRpcResponse::err(
                id,
                -32601,
                format!("Method not found: {}", other),
            )),
        )
            .into_response(),
    }
}

async fn dispatch_tool(
    state: &AppState,
    principal: &AuthPrincipal,
    name: &str,
    args: Value,
) -> ToolResult {
    let started = Instant::now();
    match name {
        "devices" | "list_devices" => {
            let devices = state
                .registry
                .list_devices_for(&principal.user_id, principal.is_admin())
                .await;
            let summary: Vec<Value> = devices
                .into_iter()
                .map(|d| {
                    json!({
                        "device_id": d.device_id,
                        "name": d.name,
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
        "transfer" | "transfer_file" => {
            let src_dev = args
                .get("from")
                .or_else(|| args.get("source_device"))
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let src_path = args
                .get("source")
                .or_else(|| args.get("source_path"))
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let dst_dev = args
                .get("to")
                .or_else(|| args.get("target_device"))
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let dst_path = args
                .get("target")
                .or_else(|| args.get("target_path"))
                .and_then(|v| v.as_str())
                .unwrap_or_default();

            if src_dev.is_empty() || dst_dev.is_empty() {
                return ToolResult::error("from and to machine names are required");
            }

            let read_res = state
                .registry
                .invoke_on_device(
                    &principal.user_id,
                    principal.is_admin(),
                    src_dev,
                    "read",
                    json!({ "path": src_path, "binary": true }),
                    30,
                )
                .await;
            let write_args = match read_res {
                Ok((true, data)) => {
                    if let Some(b64) = data.get("content_base64").and_then(|v| v.as_str()) {
                        json!({ "path": dst_path, "content_base64": b64 })
                    } else {
                        let content = data
                            .get("content")
                            .and_then(|v| v.as_str())
                            .unwrap_or_default()
                            .to_string();
                        json!({ "path": dst_path, "content": content })
                    }
                }
                Ok((false, err)) => {
                    state
                        .db
                        .log_audit(
                            &principal.user_id,
                            src_dev,
                            "transfer_file",
                            false,
                            started.elapsed().as_millis() as i32,
                        )
                        .await;
                    return ToolResult::error(format!("Failed reading from '{}': {}", src_dev, err));
                }
                Err(e) => return ToolResult::error(e.to_string()),
            };

            let write_res = state
                .registry
                .invoke_on_device(
                    &principal.user_id,
                    principal.is_admin(),
                    dst_dev,
                    "write",
                    write_args,
                    30,
                )
                .await;

            let ms = started.elapsed().as_millis() as i32;
            match write_res {
                Ok((true, write_data)) => {
                    let bytes = write_data
                        .get("bytes_written")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    state
                        .db
                        .log_audit(&principal.user_id, dst_dev, "transfer", true, ms)
                        .await;
                    ToolResult::text(format!(
                        "Transferred '{}' ({}) -> '{}' ({}) ({} bytes)",
                        src_path, src_dev, dst_path, dst_dev, bytes
                    ))
                }
                Ok((false, err)) => {
                    state
                        .db
                        .log_audit(&principal.user_id, dst_dev, "transfer_file", false, ms)
                        .await;
                    ToolResult::error(format!("Failed writing to '{}': {}", dst_dev, err))
                }
                Err(e) => ToolResult::error(e.to_string()),
            }
        }
        tool_name => {
            // Forward extension tool calls (`<slug>-<tool>` or legacy `<slug>__<tool>`)
            let ext_split = tool_name
                .split_once("__")
                .or_else(|| tool_name.split_once('-'));
            if let Some((slug, suffix)) = ext_split {
                if let Some(ext_row) = state.db.get_extension_by_slug(slug).await {
                    if !ext_row.enabled {
                        return ToolResult::error(format!(
                            "Extension '{}' is currently disabled in Pluxa.",
                            ext_row.name
                        ));
                    }
                    let res = ext::call_remote_tool(&ext_row, suffix, args).await;
                    let ms = started.elapsed().as_millis() as i32;
                    let ext_label = format!("ext:{}", slug);
                    return match res {
                        Ok(tr) => {
                            state
                                .db
                                .log_audit(
                                    &principal.user_id,
                                    &ext_label,
                                    tool_name,
                                    !tr.is_error.unwrap_or(false),
                                    ms,
                                )
                                .await;
                            tr
                        }
                        Err(e) => {
                            state
                                .db
                                .log_audit(&principal.user_id, &ext_label, tool_name, false, ms)
                                .await;
                            ToolResult::error(e.to_string())
                        }
                    };
                }
            }

            let device_id = match args.get("device").and_then(|v| v.as_str()) {
                Some(d) if !d.is_empty() => d.to_string(),
                _ => {
                    let list = state
                        .registry
                        .list_devices_for(&principal.user_id, principal.is_admin())
                        .await;
                    if list.len() == 1 {
                        list[0].device_id.clone()
                    } else {
                        return ToolResult::error(
                            "Multiple or zero machines connected. Specify the 'device' parameter (call 'list_devices' first).",
                        );
                    }
                }
            };

            let result = state
                .registry
                .invoke_on_device(
                    &principal.user_id,
                    principal.is_admin(),
                    &device_id,
                    tool_name,
                    args,
                    60,
                )
                .await;

            let ms = started.elapsed().as_millis() as i32;
            match result {
                Ok((true, data)) => {
                    state
                        .db
                        .log_audit(&principal.user_id, &device_id, tool_name, true, ms)
                        .await;
                    if let (Some(b64), Some(mime)) = (
                        data.get("image_base64").and_then(|v| v.as_str()),
                        data.get("mime_type").and_then(|v| v.as_str()),
                    ) {
                        let meta = json!({
                            "width": data.get("width"),
                            "height": data.get("height"),
                            "scaled_width": data.get("scaled_width"),
                            "scaled_height": data.get("scaled_height"),
                        });
                        ToolResult::image(
                            mime,
                            b64,
                            serde_json::to_string(&meta).unwrap_or_else(|_| "{}".to_string()),
                        )
                    } else {
                        ToolResult::text(
                            serde_json::to_string_pretty(&data)
                                .unwrap_or_else(|_| data.to_string()),
                        )
                    }
                }
                Ok((false, err)) => {
                    state
                        .db
                        .log_audit(&principal.user_id, &device_id, tool_name, false, ms)
                        .await;
                    ToolResult::error(format!(
                        "[{}] Error: {}",
                        device_id,
                        serde_json::to_string_pretty(&err).unwrap_or_else(|_| err.to_string())
                    ))
                }
                Err(e) => {
                    state
                        .db
                        .log_audit(&principal.user_id, &device_id, tool_name, false, ms)
                        .await;
                    ToolResult::error(e.to_string())
                }
            }
        }
    }
}
