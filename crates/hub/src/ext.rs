use crate::db::ExtensionRow;
use anyhow::{anyhow, Result};
use proto::{ToolResult, ToolSpec};
use reqwest::{Client, RequestBuilder};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

/// Research connections can expose private notebook metadata.
pub fn visible_to(extension: &ExtensionRow, is_admin: bool) -> bool {
    !extension.admin_only || is_admin
}

fn public_tool_name(slug: &str, remote_tool: &str) -> String {
    let separator = if slug.contains('-') { "__" } else { "-" };
    format!("{slug}{separator}{}", remote_tool.replace('_', "-"))
}

pub fn split_tool_name(name: &str) -> Option<(&str, &str)> {
    name.split_once("__")
        .or_else(|| name.split_once('-'))
        .filter(|(slug, tool)| !slug.is_empty() && !tool.is_empty())
}

pub const PROTOCOL_VERSION: &str = "2025-03-26";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    pub version: String,
    pub tools: bool,
    pub cancel: bool,
}

fn client(secs: u64) -> Client {
    Client::builder()
        .timeout(Duration::from_secs(secs))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn post_mcp(client: &Client, ext: &ExtensionRow, body: &Value) -> RequestBuilder {
    let mut req = client
        .post(ext.endpoint.trim())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", PROTOCOL_VERSION)
        .json(body);
    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }
    req
}

/// Pings an extension's health URL (or endpoint) with a short timeout.
pub async fn check_health(ext: &ExtensionRow) -> bool {
    let target = if ext.health_url.trim().is_empty() {
        ext.endpoint.trim()
    } else {
        ext.health_url.trim()
    };
    if target.is_empty() {
        return false;
    }
    let mut req = client(2).get(target);
    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }
    let Ok(resp) = req.send().await else {
        return false;
    };
    if !(resp.status().is_success() || resp.status().as_u16() == 405) {
        return false;
    }
    if let Ok(body) = resp.json::<Value>().await {
        if body.get("ok").and_then(Value::as_bool) == Some(false) {
            return false;
        }
        if matches!(
            body.get("status").and_then(Value::as_str),
            Some("down" | "unhealthy" | "error")
        ) {
            return false;
        }
    }
    true
}

/// Negotiates MCP protocol version and discovers extension capabilities via `initialize`.
pub async fn discover(ext: &ExtensionRow) -> Result<Capabilities> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": Uuid::new_v4().to_string(),
        "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {
                "name": "pluxa-hub",
                "version": env!("CARGO_PKG_VERSION"),
            }
        }
    });
    let resp = post_mcp(&client(4), ext, &body).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' initialize returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }
    let payload: Value = resp.json().await?;
    if let Some(err) = payload.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or_default();
        if code == -32601 {
            return Ok(Capabilities {
                version: PROTOCOL_VERSION.to_string(),
                tools: true,
                cancel: false,
            });
        }
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Initialize failed");
        return Err(anyhow!("Extension '{}' [{}]: {}", ext.slug, code, msg));
    }
    let result = payload.get("result").cloned().unwrap_or_else(|| json!({}));
    let version = result
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(PROTOCOL_VERSION)
        .to_string();
    let caps = result.get("capabilities");
    let tools = caps.and_then(|c| c.get("tools")).is_some();
    let cancel = caps
        .and_then(|c| c.get("experimental"))
        .and_then(|e| e.get("cancellation"))
        .is_some()
        || caps.and_then(|c| c.get("cancellation")).is_some();
    Ok(Capabilities {
        version,
        tools,
        cancel,
    })
}

/// Fetches tools from an external Streamable HTTP MCP extension and exposes namespaced tool names.
pub async fn list_remote_tools(ext: &ExtensionRow) -> Result<Vec<ToolSpec>> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    let resp = post_mcp(&client(6), ext, &body).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }

    let payload: Value = resp.json().await?;
    let list = payload
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();

    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let Some(raw_name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let desc = item
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        let schema = item
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
        out.push(ToolSpec {
            name: public_tool_name(&ext.slug, raw_name),
            description: format!("[{}] {}", ext.name, desc),
            input_schema: schema,
            annotations: item.get("annotations").cloned(),
        });
    }
    Ok(out)
}

/// Resolves a clean kebab-case suffix back to the remote extension's native tool name (e.g. `search-papers` -> `search_papers`).
async fn resolve_remote_tool_name(ext: &ExtensionRow, suffix: &str) -> String {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    if let Ok(resp) = post_mcp(&client(4), ext, &body).send().await {
        if let Ok(payload) = resp.json::<Value>().await {
            if let Some(list) = payload
                .get("result")
                .and_then(|r| r.get("tools"))
                .and_then(|t| t.as_array())
            {
                for item in list {
                    if let Some(raw) = item.get("name").and_then(|v| v.as_str()) {
                        if raw == suffix || raw.replace('_', "-") == suffix {
                            return raw.to_string();
                        }
                    }
                }
            }
        }
    }
    suffix.replace('-', "_")
}

async fn notify_cancel(ext: &ExtensionRow, request_id: &str, reason: &str) {
    let body = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": {
            "requestId": request_id,
            "reason": reason,
        }
    });
    let _ = post_mcp(&client(2), ext, &body).send().await;
}

fn tool_timeout(tool_suffix: &str) -> Duration {
    let norm = tool_suffix.trim().to_ascii_lowercase().replace('_', "-");
    let heavy = matches!(norm.as_str(), "ingest" | "draft" | "find" | "compile")
        || norm
            .split('-')
            .any(|part| matches!(part, "ingest" | "draft" | "find" | "compile"));
    if heavy {
        Duration::from_secs(90)
    } else {
        Duration::from_secs(30)
    }
}

/// Forwards a `tools/call` invocation to a registered external MCP extension with timeout cancellation.
pub async fn call_remote_tool(
    ext: &ExtensionRow,
    tool_suffix: &str,
    args: Value,
) -> Result<ToolResult> {
    call_with_timeout(ext, tool_suffix, args, tool_timeout(tool_suffix)).await
}

pub async fn call_with_timeout(
    ext: &ExtensionRow,
    tool_suffix: &str,
    args: Value,
    timeout: Duration,
) -> Result<ToolResult> {
    let raw_tool = resolve_remote_tool_name(ext, tool_suffix).await;
    let req_id = Uuid::new_v4().to_string();
    let body = json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "method": "tools/call",
        "params": {
            "name": raw_tool,
            "arguments": args
        }
    });

    let http = client(timeout.as_secs().max(1) + 2);
    let resp = match tokio::time::timeout(timeout, post_mcp(&http, ext, &body).send()).await {
        Ok(res) => res?,
        Err(_) => {
            notify_cancel(ext, &req_id, "timeout").await;
            return Err(anyhow!(
                "Extension '{}' timed out after {}s (cancellation sent)",
                ext.slug,
                timeout.as_secs()
            ));
        }
    };

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }

    let payload: Value = resp.json().await?;
    if let Some(err) = payload.get("error") {
        let code = err.get("code").and_then(Value::as_i64);
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Remote extension error");
        let text = match code {
            Some(c) => format!("[{c}] {msg}"),
            None => msg.to_string(),
        };
        return Ok(ToolResult::error(text));
    }

    let result = payload.get("result").cloned().unwrap_or_else(|| json!({}));
    if let Ok(parsed) = serde_json::from_value::<ToolResult>(result.clone()) {
        return Ok(parsed);
    }

    Ok(ToolResult::text(
        serde_json::to_string_pretty(&result).unwrap_or_else(|_| "{}".to_string()),
    ))
}


#[cfg(test)]
mod naming_tests {
    use super::*;

    #[test]
    fn advertised_extension_tools_route_to_the_same_slug() {
        for slug in ["research", "research-lab"] {
            let name = public_tool_name(slug, "run_status");
            assert_eq!(split_tool_name(&name), Some((slug, "run-status")));
        }
        assert_eq!(split_tool_name("research-lab__run_status"), Some(("research-lab", "run_status")));
        assert_eq!(split_tool_name("research-lab-status"), Some(("research", "lab-status")));
        assert_eq!(split_tool_name("research__"), None);
    }

    #[test]
    fn timeout_scales_for_heavy_extension_tools() {
        for heavy in ["ingest", "draft", "find", "compile", "ingest-pdf", "latex_compile"] {
            assert_eq!(tool_timeout(heavy), Duration::from_secs(90), "expected 90s for {heavy}");
        }
        for fast in ["notes", "reviews", "backup", "status", "refs"] {
            assert_eq!(tool_timeout(fast), Duration::from_secs(30), "expected 30s for {fast}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;

    #[derive(Default)]
    struct MockState {
        cancelled: Mutex<Vec<String>>,
        versions: Mutex<Vec<String>>,
    }

    async fn mock_mcp(
        State(state): State<Arc<MockState>>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> Json<Value> {
        if let Some(v) = headers
            .get("mcp-protocol-version")
            .and_then(|v| v.to_str().ok())
        {
            state.versions.lock().unwrap().push(v.to_string());
        }
        let id = body.get("id").cloned().unwrap_or(Value::Null);
        match body.get("method").and_then(Value::as_str).unwrap_or("") {
            "initialize" => Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": { "tools": {}, "cancellation": {} }
                }
            })),
            "tools/list" => Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        { "name": "slow_task", "description": "Slow", "inputSchema": { "type": "object" } },
                        { "name": "fail_task", "description": "Fail", "inputSchema": { "type": "object" } }
                    ]
                }
            })),
            "tools/call" => {
                let name = body["params"]["name"].as_str().unwrap_or("");
                if name == "slow_task" {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    Json(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "late" }] } }))
                } else {
                    Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32001, "message": "boom" } }))
                }
            }
            "notifications/cancelled" => {
                if let Some(rid) = body["params"]["requestId"].as_str() {
                    state.cancelled.lock().unwrap().push(rid.to_string());
                }
                Json(json!({}))
            }
            _ => Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not found" } })),
        }
    }

    fn ext_row(endpoint: String) -> ExtensionRow {
        ExtensionRow {
            id: "ext-1".into(),
            slug: "research".into(),
            name: "Research".into(),
            endpoint,
            health_url: String::new(),
            token: "tok".into(),
            has_token: true,
            enabled: true,
            admin_only: false,
            created_at: chrono::Utc::now(),
        }
    }

    #[tokio::test]
    async fn discovers_capabilities_maps_errors_and_propagates_cancel() {
        let state = Arc::new(MockState::default());
        let app = Router::new()
            .route("/mcp", post(mock_mcp))
            .with_state(state.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let ext = ext_row(format!("http://{addr}/mcp"));
        let caps = discover(&ext).await.unwrap();
        assert_eq!(
            caps,
            Capabilities {
                version: PROTOCOL_VERSION.to_string(),
                tools: true,
                cancel: true,
            }
        );

        let err = call_remote_tool(&ext, "fail-task", json!({}))
            .await
            .unwrap();
        assert_eq!(err.is_error, Some(true));
        assert!(err.content[0]
            .text
            .as_deref()
            .unwrap()
            .contains("[-32001] boom"));

        let timed_out = call_with_timeout(&ext, "slow-task", json!({}), Duration::from_millis(50))
            .await
            .unwrap_err();
        assert!(timed_out.to_string().contains("cancellation sent"));
        assert_eq!(state.cancelled.lock().unwrap().len(), 1);
        assert!(state
            .versions
            .lock()
            .unwrap()
            .iter()
            .all(|v| v == PROTOCOL_VERSION));
    }
}
