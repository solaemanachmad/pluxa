use crate::db::ExtensionRow;
use anyhow::{anyhow, Result};
use proto::{ToolResult, ToolSpec};
use reqwest::Client;
use serde_json::{json, Value};
use std::time::Duration;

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

fn build_client(timeout_secs: u64) -> Client {
    Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .unwrap_or_else(|_| Client::new())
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
    let client = build_client(2);
    let mut req = client.get(target);
    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }
    match req.send().await {
        Ok(resp) => resp.status().is_success() || resp.status().as_u16() == 405,
        Err(_) => false,
    }
}

/// Fetches tools from an external Streamable HTTP MCP extension and exposes namespaced tool names.
pub async fn list_remote_tools(ext: &ExtensionRow) -> Result<Vec<ToolSpec>> {
    let client = build_client(6);
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });

    let mut req = client
        .post(ext.endpoint.trim())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .json(&body);

    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }

    let resp = req.send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Extension '{}' returned HTTP {}", ext.slug, resp.status()));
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
    let client = build_client(4);
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/list",
        "params": {}
    });
    let mut req = client
        .post(ext.endpoint.trim())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .json(&body);
    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }
    if let Ok(resp) = req.send().await {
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

/// Forwards a `tools/call` invocation to a registered external MCP extension.
pub async fn call_remote_tool(
    ext: &ExtensionRow,
    tool_suffix: &str,
    args: Value,
) -> Result<ToolResult> {
    let raw_tool = resolve_remote_tool_name(ext, tool_suffix).await;
    let client = build_client(30);
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": raw_tool,
            "arguments": args
        }
    });

    let mut req = client
        .post(ext.endpoint.trim())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .json(&body);

    if !ext.token.trim().is_empty() {
        req = req.bearer_auth(ext.token.trim());
    }

    let resp = req.send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!(
            "Extension '{}' returned HTTP {}",
            ext.slug,
            resp.status()
        ));
    }

    let payload: Value = resp.json().await?;
    if let Some(err) = payload.get("error") {
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Remote extension error");
        return Ok(ToolResult::error(msg));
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
}
