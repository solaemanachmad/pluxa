use crate::db::ExtensionRow;
use anyhow::{anyhow, Result};
use proto::{ToolResult, ToolSpec};
use reqwest::{Client, RequestBuilder, Response};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::RwLock;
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

static SESSION_CACHE: OnceLock<RwLock<HashMap<String, String>>> = OnceLock::new();

fn session_cache() -> &'static RwLock<HashMap<String, String>> {
    SESSION_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn session_key(ext: &ExtensionRow) -> String {
    format!("{}:{}", ext.id, ext.endpoint.trim())
}

async fn get_cached_session(ext: &ExtensionRow) -> Option<String> {
    session_cache().read().await.get(&session_key(ext)).cloned()
}

async fn set_cached_session(ext: &ExtensionRow, sid: String) {
    if !sid.trim().is_empty() {
        session_cache().write().await.insert(session_key(ext), sid);
    }
}

async fn clear_cached_session(ext: &ExtensionRow) {
    session_cache().write().await.remove(&session_key(ext));
}

fn client(secs: u64) -> Client {
    Client::builder()
        .timeout(Duration::from_secs(secs))
        .build()
        .unwrap_or_else(|_| Client::new())
}

fn post_mcp(
    client: &Client,
    ext: &ExtensionRow,
    body: &Value,
    session_id: Option<&str>,
) -> RequestBuilder {
    let mut req = client
        .post(ext.endpoint.trim())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", PROTOCOL_VERSION)
        .json(body);
    if let Some(sid) = session_id {
        if !sid.trim().is_empty() {
            req = req.header("mcp-session-id", sid.trim());
        }
    }
    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }
    req
}

/// Parses either a direct JSON-RPC response or a Streamable HTTP `text/event-stream` (`data: {...}`) payload.
async fn parse_mcp_response(resp: Response) -> Result<(Option<String>, Value)> {
    let sid = resp
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = resp.text().await?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok((sid, json!({})));
    }
    if content_type.contains("text/event-stream") || trimmed.starts_with("event:") || trimmed.starts_with("data:") {
        let mut last_json: Option<Value> = None;
        for line in trimmed.lines() {
            let l = line.trim();
            if let Some(data) = l.strip_prefix("data:") {
                let candidate = data.trim();
                if candidate.is_empty() || candidate == "[DONE]" {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(candidate) {
                    last_json = Some(val);
                }
            }
        }
        if let Some(val) = last_json {
            return Ok((sid, val));
        }
        return Err(anyhow!("Could not parse SSE JSON-RPC payload from extension"));
    }
    let val: Value = serde_json::from_str(trimmed)?;
    Ok((sid, val))
}

async fn init_session(ext: &ExtensionRow) -> Result<(Option<String>, Value)> {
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
    let resp = post_mcp(&client(6), ext, &body, None).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' initialize returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }
    let (sid, payload) = parse_mcp_response(resp).await?;
    if let Some(ref s) = sid {
        set_cached_session(ext, s.clone()).await;
        let notif = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
            "params": {}
        });
        let _ = post_mcp(&client(3), ext, &notif, Some(s)).send().await;
    }
    Ok((sid, payload))
}

async fn ensure_session(ext: &ExtensionRow) -> Option<String> {
    if let Some(sid) = get_cached_session(ext).await {
        return Some(sid);
    }
    init_session(ext).await.ok().and_then(|(sid, _)| sid)
}

/// Pings an extension's health URL (or MCP endpoint) with a short timeout.
pub async fn check_health(ext: &ExtensionRow) -> bool {
    let target = if ext.health_url.trim().is_empty() {
        ext.endpoint.trim()
    } else {
        ext.health_url.trim()
    };
    if target.is_empty() {
        return false;
    }
    // Streamable HTTP MCP servers without a dedicated /health route (e.g. Playwright MCP)
    if target == ext.endpoint.trim() || target.ends_with("/mcp") {
        if discover(ext).await.is_ok() {
            return true;
        }
    }
    let mut req = client(2).get(target);
    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }
    let Ok(resp) = req.send().await else {
        return false;
    };
    let code = resp.status().as_u16();
    if !(resp.status().is_success() || matches!(code, 400 | 405 | 406)) {
        return false;
    }
    if resp.status().is_success() {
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
    }
    true
}

/// Negotiates MCP protocol version and discovers extension capabilities via `initialize`.
pub async fn discover(ext: &ExtensionRow) -> Result<Capabilities> {
    let (_, payload) = init_session(ext).await?;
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

async fn send_with_session_retry(
    ext: &ExtensionRow,
    body: &Value,
    timeout: Duration,
) -> Result<Response> {
    let http = client(timeout.as_secs().max(1) + 2);
    let sid = ensure_session(ext).await;
    let resp = tokio::time::timeout(timeout, post_mcp(&http, ext, body, sid.as_deref()).send())
        .await
        .map_err(|_| anyhow!("timeout"))??;
    if matches!(resp.status().as_u16(), 400 | 404) && sid.is_some() {
        clear_cached_session(ext).await;
        if let Ok((new_sid, _)) = init_session(ext).await {
            let retry = tokio::time::timeout(
                timeout,
                post_mcp(&http, ext, body, new_sid.as_deref()).send(),
            )
            .await
            .map_err(|_| anyhow!("timeout"))??;
            return Ok(retry);
        }
    }
    Ok(resp)
}

/// Fetches tools from an external Streamable HTTP MCP extension and exposes namespaced tool names.
pub async fn list_remote_tools(ext: &ExtensionRow) -> Result<Vec<ToolSpec>> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    let resp = send_with_session_retry(ext, &body, Duration::from_secs(8)).await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }

    let (sid, payload) = parse_mcp_response(resp).await?;
    if let Some(s) = sid {
        set_cached_session(ext, s).await;
    }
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
    if let Ok(resp) = send_with_session_retry(ext, &body, Duration::from_secs(5)).await {
        if let Ok((_, payload)) = parse_mcp_response(resp).await {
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
    let sid = get_cached_session(ext).await;
    let _ = post_mcp(&client(2), ext, &body, sid.as_deref()).send().await;
}

fn tool_timeout(tool_suffix: &str) -> Duration {
    let norm = tool_suffix.trim().to_ascii_lowercase().replace('_', "-");
    let heavy = matches!(
        norm.as_str(),
        "ingest" | "draft" | "find" | "compile" | "navigate" | "snapshot" | "screenshot"
    ) || norm.split('-').any(|part| {
        matches!(
            part,
            "ingest" | "draft" | "find" | "compile" | "browser" | "navigate" | "wait" | "download"
        )
    });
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

    let resp = match send_with_session_retry(ext, &body, timeout).await {
        Ok(res) => res,
        Err(err) if err.to_string() == "timeout" => {
            notify_cancel(ext, &req_id, "timeout").await;
            return Err(anyhow!(
                "Extension '{}' timed out after {}s (cancellation sent)",
                ext.slug,
                timeout.as_secs()
            ));
        }
        Err(err) => return Err(err),
    };

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }

    let (sid, payload) = parse_mcp_response(resp).await?;
    if let Some(s) = sid {
        set_cached_session(ext, s).await;
    }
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
        for heavy in [
            "ingest",
            "draft",
            "find",
            "compile",
            "ingest-pdf",
            "latex_compile",
            "browser-navigate",
        ] {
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
    use axum::{
        extract::State,
        http::{HeaderMap, HeaderValue, StatusCode},
        response::IntoResponse,
        routing::post,
        Json, Router,
    };
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;

    #[derive(Default)]
    struct MockState {
        cancelled: Mutex<Vec<String>>,
        versions: Mutex<Vec<String>>,
        sessions_seen: Mutex<Vec<String>>,
    }

    async fn mock_mcp(
        State(state): State<Arc<MockState>>,
        headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> axum::response::Response {
        if let Some(v) = headers
            .get("mcp-protocol-version")
            .and_then(|v| v.to_str().ok())
        {
            state.versions.lock().unwrap().push(v.to_string());
        }
        if let Some(sid) = headers.get("mcp-session-id").and_then(|v| v.to_str().ok()) {
            state.sessions_seen.lock().unwrap().push(sid.to_string());
        }
        let id = body.get("id").cloned().unwrap_or(Value::Null);
        match body.get("method").and_then(Value::as_str).unwrap_or("") {
            "initialize" => {
                let mut resp = Json(json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "protocolVersion": PROTOCOL_VERSION,
                        "capabilities": { "tools": {}, "cancellation": {} }
                    }
                }))
                .into_response();
                resp.headers_mut()
                    .insert("mcp-session-id", HeaderValue::from_static("sess-pw-1"));
                resp
            }
            "notifications/initialized" => StatusCode::ACCEPTED.into_response(),
            "tools/list" => {
                let payload = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "tools": [
                            { "name": "slow_task", "description": "Slow", "inputSchema": { "type": "object" } },
                            { "name": "fail_task", "description": "Fail", "inputSchema": { "type": "object" } },
                            { "name": "browser_navigate", "description": "Navigate", "inputSchema": { "type": "object" } }
                        ]
                    }
                });
                let sse = format!("event: message\ndata: {payload}\n\n");
                (
                    StatusCode::OK,
                    [("content-type", "text/event-stream")],
                    sse,
                )
                    .into_response()
            }
            "tools/call" => {
                let name = body["params"]["name"].as_str().unwrap_or("");
                if name == "slow_task" {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    Json(json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "late" }] } })).into_response()
                } else if name == "browser_navigate" {
                    let payload = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "content": [{ "type": "text", "text": "navigated ok" }] }
                    });
                    let sse = format!("event: message\ndata: {payload}\n\n");
                    (
                        StatusCode::OK,
                        [("content-type", "text/event-stream")],
                        sse,
                    )
                        .into_response()
                } else {
                    Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32001, "message": "boom" } })).into_response()
                }
            }
            "notifications/cancelled" => {
                if let Some(rid) = body["params"]["requestId"].as_str() {
                    state.cancelled.lock().unwrap().push(rid.to_string());
                }
                Json(json!({})).into_response()
            }
            _ => Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not found" } })).into_response(),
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

        let nav = call_remote_tool(&ext, "browser-navigate", json!({ "url": "https://example.com" }))
            .await
            .unwrap();
        assert_eq!(nav.content[0].text.as_deref(), Some("navigated ok"));
        assert!(state.sessions_seen.lock().unwrap().iter().any(|s| s == "sess-pw-1"));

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
