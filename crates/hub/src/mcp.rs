use crate::auth::{self, AuthPrincipal};
use crate::ext;
use crate::skills;
use crate::AppState;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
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
        "devices"
        | "info"
        | "files"
        | "read"
        | "screen"
        | "ui"
        | "desktop_windows"
        | "jobs_status"
        | "artifacts_list"
        | "kaggle_list_connections"
        | "kaggle_list_notebooks"
        | "kaggle_prepare_run"
        | "kaggle_get_run"
        | "github_list_repos"
        | "github_get_repo_ref"
        | "skills_list"
        | "skill_read" => json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }),
        "write" | "mkdir" | "transfer" | "clip" => json!({
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }),
        "delete" => json!({
            "readOnlyHint": false,
            "destructiveHint": true,
            "idempotentHint": false,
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
                    "tools": { "listChanged": true },
                    "prompts": { "listChanged": true }
                },
                "serverInfo": {
                    "name": "pluxa",
                    "title": "Pluxa",
                    "version": "0.2.0",
                    "description": "Self-hosted multi-device MCP control plane for files, terminal, desktop automation, and pluggable extensions.",
                    "websiteUrl": state.config.public_url
                },
                "instructions": "Call 'skills_list' / 'skill_read' (or MCP prompts) for workflow SOPs before complex operations. Use 'devices' for connected machines. For cloud ML: use 'github_list_repos' / 'github_get_repo_ref' for GitHub sources, 'kaggle_list_connections' / 'kaggle_list_notebooks' / 'kaggle_prepare_run' (only target is required; defaults to push + cpu and auto-resolves GitHub SHA) / 'kaggle_submit_run' / 'kaggle_get_run' for Kaggle. For 2-8 accounts in parallel, use 'kaggle_run_batch' twice: first with confirm=false to get approval_ids, then the same arguments with confirm=true and those IDs after user confirmation. 'jobs_status' includes cloud runs. Use 'research_*' tools for research notes."
            });
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, result))).into_response()
        }
        "notifications/initialized" => {
            (StatusCode::OK, Json(JsonRpcResponse::ok(id, json!({})))).into_response()
        }
        "tools/list" => {
            let mut tools = vec![
                ToolSpec {
                    name: "skills_list".into(),
                    description: "List enabled Pluxa Agent Skills (SKILL.md workflows) available to your account.".into(),
                    input_schema: json!({ "type": "object", "properties": {} }),
                    annotations: Some(default_annotations("skills_list")),
                },
                ToolSpec {
                    name: "skill_read".into(),
                    description: "Read the full SKILL.md instructions for an enabled Pluxa Agent Skill by slug.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "slug": { "type": "string", "description": "Skill slug (e.g. pluxa-compute, pluxa-machines)" }
                        },
                        "required": ["slug"]
                    }),
                    annotations: Some(default_annotations("skill_read")),
                },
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
                ToolSpec {
                    name: "artifacts_list".into(),
                    description: "List metadata for completed artifacts owned by the authenticated account.".into(),
                    input_schema: json!({ "type": "object", "properties": {} }),
                    annotations: Some(default_annotations("artifacts_list")),
                },
                ToolSpec {
                    name: "jobs_status".into(),
                    description: "List recent device inspection jobs and cloud runs (including Kaggle) belonging to the authenticated account.".into(),
                    input_schema: json!({ "type": "object", "properties": {} }),
                    annotations: Some(default_annotations("jobs_status")),
                },
                ToolSpec {
                    name: "kaggle_list_connections".into(),
                    description: "List verified Kaggle accounts connected to the caller's Pluxa account.".into(),
                    input_schema: json!({ "type": "object", "properties": {} }),
                    annotations: Some(default_annotations("kaggle_list_connections")),
                },
                ToolSpec {
                    name: "kaggle_list_notebooks".into(),
                    description: "List owned Kaggle notebooks for an account connection (auto-selects if only 1 exists) or inspect an authorized notebook reference.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "connection_id": { "type": "string" },
                            "page": { "type": "integer", "minimum": 1 },
                            "search": { "type": "string" },
                            "notebook": { "type": "string" }
                        }
                    }),
                    annotations: Some(default_annotations("kaggle_list_notebooks")),
                },
                ToolSpec {
                    name: "kaggle_prepare_run".into(),
                    description: "Validate and prepare a Kaggle notebook execution summary requiring Console approval before submission.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "connection_id": { "type": "string" },
                            "action": { "type": "string", "enum": ["create", "push"] },
                            "target": { "type": "string" },
                            "source_repo": { "type": "string" },
                            "source_path": { "type": "string" },
                            "revision": { "type": "string" },
                            "accelerator": { "type": "string", "enum": ["cpu", "gpu", "tpu"] },
                            "dataset_sources": { "type": "array", "items": { "type": "string" }, "description": "Kaggle datasets (owner/slug) to attach as inputs. Omit to keep the notebook's current datasets; [] detaches all. Each must be readable by the connected account (shared or public)." }
                        },
                        "required": ["target"]
                    }),
                    annotations: Some(default_annotations("kaggle_prepare_run")),
                },
                ToolSpec {
                    name: "kaggle_submit_run".into(),
                    description: "Submit a Kaggle notebook run using a single-use Console approval_id bound to exact parameters.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "connection_id": { "type": "string" },
                            "action": { "type": "string", "enum": ["create", "push"] },
                            "target": { "type": "string" },
                            "source_repo": { "type": "string" },
                            "source_path": { "type": "string" },
                            "revision": { "type": "string" },
                            "accelerator": { "type": "string", "enum": ["cpu", "gpu", "tpu"] },
                            "dataset_sources": { "type": "array", "items": { "type": "string" }, "description": "Kaggle datasets (owner/slug) to attach as inputs. Omit to keep the notebook's current datasets; [] detaches all. Each must be readable by the connected account (shared or public)." },
                            "idempotency_key": { "type": "string" },
                            "approval_id": { "type": "string" }
                        },
                        "required": ["connection_id", "action", "target", "revision", "accelerator", "idempotency_key", "approval_id"]
                    }),
                    annotations: Some(default_annotations("kaggle_submit_run")),
                },
                ToolSpec {
                    name: "kaggle_run_batch".into(),
                    description: "Plan and submit one notebook to 2-8 Kaggle accounts in parallel. Call first with confirm=false to validate targets, pin SHAs, and receive single-use approval_ids; call again with confirm=true and those approval_ids after user confirmation.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "idempotency_key": { "type": "string", "description": "Stable batch key; per-item keys are derived with an index suffix." },
                            "items": {
                                "type": "array",
                                "minItems": 1,
                                "maxItems": 8,
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "connection_id": { "type": "string" },
                                        "action": { "type": "string", "enum": ["create", "push"] },
                                        "target": { "type": "string", "description": "owner/slug, must match the connected Kaggle account" },
                                        "source_repo": { "type": "string" },
                                        "source_path": { "type": "string", "description": "GitHub path ending in .ipynb" },
                                        "revision": { "type": "string", "description": "40-character SHA or a branch/tag to resolve" },
                                        "accelerator": { "type": "string", "enum": ["cpu", "gpu", "tpu"] },
                                        "dataset_sources": { "type": "array", "items": { "type": "string" }, "description": "owner/slug datasets; each must be readable by that account" }
                                    },
                                    "required": ["connection_id", "action", "target", "source_repo", "source_path", "revision", "accelerator"]
                                }
                            },
                            "confirm": { "type": "boolean", "description": "false returns a plan + approval_ids; true submits the batch" },
                            "approval_ids": { "type": "array", "items": { "type": "string" }, "description": "Required when confirm=true, one per item in the same order" }
                        },
                        "required": ["idempotency_key", "items"]
                    }),
                    annotations: Some(default_annotations("kaggle_run_batch")),
                },
                ToolSpec {
                    name: "kaggle_get_run".into(),
                    description: "Get status, output metadata, and W&B artifact references for a Kaggle run owned by the caller.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": { "run_id": { "type": "string" } },
                        "required": ["run_id"]
                    }),
                    annotations: Some(default_annotations("kaggle_get_run")),
                },
                ToolSpec {
                    name: "github_list_repos".into(),
                    description: "List GitHub repositories accessible via the caller's connected GitHub account.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "connection_id": { "type": "string" },
                            "page": { "type": "integer", "minimum": 1 },
                            "search": { "type": "string" }
                        }
                    }),
                    annotations: Some(default_annotations("github_list_repos")),
                },
                ToolSpec {
                    name: "github_get_repo_ref".into(),
                    description: "Resolve a GitHub branch or tag to its exact commit SHA for reproducible Kaggle runs.".into(),
                    input_schema: json!({
                        "type": "object",
                        "properties": {
                            "connection_id": { "type": "string" },
                            "repo": { "type": "string" },
                            "ref": { "type": "string" }
                        },
                        "required": ["repo"]
                    }),
                    annotations: Some(default_annotations("github_get_repo_ref")),
                },
            ];

            let devices = state
                .registry
                .list_devices_for(&principal.user_id, principal.is_admin())
                .await;
            let mut seen = std::collections::HashSet::new();
            seen.insert("devices".to_string());
            seen.insert("jobs_status".to_string());
            seen.insert("artifacts_list".to_string());
            seen.insert("transfer".to_string());
            seen.insert("kaggle_list_connections".to_string());
            seen.insert("kaggle_list_notebooks".to_string());
            seen.insert("kaggle_prepare_run".to_string());
            seen.insert("kaggle_submit_run".to_string());
            seen.insert("kaggle_run_batch".to_string());
            seen.insert("kaggle_get_run".to_string());
            seen.insert("github_list_repos".to_string());
            seen.insert("github_get_repo_ref".to_string());

            for dev in devices {
                for spec in &dev.tools {
                    // Normalize legacy agent names to clean single-word names
                    if spec.name == "pty_session" || !dev.allows_tool(&spec.name) {
                        continue;
                    }
                    let mut t = spec.clone();
                    t.name = match t.name.as_str() {
                        "fs_list" => "files".to_string(),
                        "fs_read" => "read".to_string(),
                        "fs_write" => "write".to_string(),
                        "shell_exec" => "run".to_string(),
                        "sys_info" => "info".to_string(),
                        _ => t.name,
                    };
                    if t.name == "clip" {
                        t.description = "Read the Windows clipboard, or supply text to replace it. Each device independently enables read and write.".into();
                        t.input_schema = json!({
                            "type": "object",
                            "properties": { "device": { "type": "string" }, "text": { "type": "string" } }
                        });
                    }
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
                for e in exts.into_iter().filter(|e| e.enabled && ext::visible_to(e, principal.is_admin())) {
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
        "prompts/list" => {
            match skills::list_skills_for_user(&state, &principal.user_id).await {
                Ok(list) => {
                    let prompts: Vec<Value> = list
                        .into_iter()
                        .filter(|s| s.enabled)
                        .map(|s| {
                            json!({
                                "name": s.slug,
                                "title": s.name,
                                "description": s.description,
                                "arguments": [
                                    {
                                        "name": "task",
                                        "description": "Optional specific goal or context for this skill",
                                        "required": false
                                    }
                                ]
                            })
                        })
                        .collect();
                    (
                        StatusCode::OK,
                        Json(JsonRpcResponse::ok(id, json!({ "prompts": prompts }))),
                    )
                        .into_response()
                }
                Err(err) => (
                    StatusCode::OK,
                    Json(JsonRpcResponse::err(id, -32603, format!("Failed to list skills: {err}"))),
                )
                    .into_response(),
            }
        }
        "prompts/get" => {
            let params = req.params.unwrap_or_else(|| json!({}));
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let task = params
                .get("arguments")
                .and_then(|a| a.get("task"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());

            match skills::get_enabled_skill_for_user(&state, &principal.user_id, name).await {
                Ok(Some(skill)) => {
                    let mut text = skill.raw_md;
                    if let Some(t) = task {
                        text.push_str(&format!("\n\n---\nUser task: {t}\n"));
                    }
                    let result = json!({
                        "description": skill.description,
                        "messages": [
                            {
                                "role": "user",
                                "content": {
                                    "type": "text",
                                    "text": text
                                }
                            }
                        ]
                    });
                    (StatusCode::OK, Json(JsonRpcResponse::ok(id, result))).into_response()
                }
                Ok(None) => (
                    StatusCode::OK,
                    Json(JsonRpcResponse::err(
                        id,
                        -32602,
                        format!("Skill '{}' not found or disabled.", name),
                    )),
                )
                    .into_response(),
                Err(err) => (
                    StatusCode::OK,
                    Json(JsonRpcResponse::err(id, -32603, format!("Failed to load skill: {err}"))),
                )
                    .into_response(),
            }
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
        "skills_list" => match skills::list_skills_for_user(state, &principal.user_id).await {
            Ok(list) => {
                let items: Vec<Value> = list
                    .into_iter()
                    .filter(|s| s.enabled)
                    .map(|s| {
                        json!({
                            "slug": s.slug,
                            "name": s.name,
                            "description": s.description,
                            "source": s.source,
                        })
                    })
                    .collect();
                ToolResult::text(serde_json::to_string_pretty(&json!({ "skills": items })).unwrap_or_default())
            }
            Err(err) => ToolResult::error(format!("Failed to list skills: {err}")),
        },
        "skill_read" => {
            let slug = args.get("slug").and_then(Value::as_str).unwrap_or_default();
            if slug.trim().is_empty() {
                return ToolResult::error("Missing 'slug' parameter.");
            }
            match skills::get_enabled_skill_for_user(state, &principal.user_id, slug).await {
                Ok(Some(skill)) => ToolResult::text(skill.raw_md),
                Ok(None) => ToolResult::error(format!("Skill '{}' not found or disabled.", slug)),
                Err(err) => ToolResult::error(format!("Failed to read skill: {err}")),
            }
        }
        "pty_session" => ToolResult::error("Interactive PTY sessions require a console login."),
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
                        "tools": d.tools.iter().filter(|tool| tool.name != "pty_session" && d.allows_tool(&tool.name)).map(|tool| &tool.name).collect::<Vec<_>>(),
                    })
                })
                .collect();
            ToolResult::text(
                serde_json::to_string_pretty(&summary).unwrap_or_else(|_| "[]".to_string()),
            )
        }
        "artifacts_list" => match state.db.list_artifacts(&principal.user_id).await {
            Ok(artifacts) => {
                let completed: Vec<_> = artifacts.into_iter().filter(|item| item.completed).collect();
                ToolResult::text(json!({ "artifacts": completed }).to_string())
            }
            Err(err) => {
                tracing::error!(%err, "Could not read artifact metadata for MCP");
                ToolResult::error("Could not read artifact metadata.")
            }
        },
        "jobs_status" => {
            let jobs = state.db.list_device_jobs(&principal.user_id).await;
            let runs = crate::runs::list_recent_runs_for_user(state, &principal.user_id).await;
            match (jobs, runs) {
                (Ok(jobs), Ok(runs)) => {
                    ToolResult::text(json!({ "jobs": jobs, "runs": runs }).to_string())
                }
                (Err(err), _) => {
                    tracing::error!(%err, "Could not read device jobs for MCP");
                    ToolResult::error("Could not read device jobs.")
                }
                (_, Err(err)) => {
                    tracing::error!(%err, "Could not read cloud runs for MCP");
                    ToolResult::error("Could not read cloud runs.")
                }
            }
        }
        "kaggle_list_connections" => match crate::kaggle::mcp_list_connections(state, principal).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "kaggle_list_notebooks" => match crate::kaggle::mcp_list_notebooks(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "kaggle_prepare_run" => match crate::kaggle::mcp_prepare_run(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "kaggle_submit_run" => match crate::kaggle::mcp_submit_run(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "kaggle_run_batch" => match crate::kaggle::mcp_run_batch(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "kaggle_get_run" => match crate::kaggle::mcp_get_run(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "github_list_repos" => match crate::github_conn::mcp_list_repos(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
        "github_get_repo_ref" => match crate::github_conn::mcp_get_repo_ref(state, principal, &args).await {
            Ok(val) => ToolResult::text(val.to_string()),
            Err(err) => ToolResult::error(err.to_string()),
        },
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
            let (mut write_args, sha256) = match read_res {
                Ok((true, data)) => {
                    if let Some(b64) = data.get("content_base64").and_then(Value::as_str) {
                        if b64.len() > (25usize * 1024 * 1024).div_ceil(3) * 4 {
                            return ToolResult::error("Source file exceeds the 25 MB transfer limit");
                        }
                        let Ok(bytes) = STANDARD.decode(b64) else {
                            return ToolResult::error("Source agent returned invalid file data");
                        };
                        (json!({ "path": dst_path, "content_base64": b64 }), format!("{:x}", Sha256::digest(bytes)))
                    } else if let Some(text) = data.get("content").and_then(Value::as_str) {
                        (json!({ "path": dst_path, "content": text }), format!("{:x}", Sha256::digest(text.as_bytes())))
                    } else {
                        return ToolResult::error("Source agent returned no file data");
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

            write_args["sha256"] = json!(sha256);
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
                    let integrity = match write_data.get("sha256").and_then(Value::as_str) {
                        Some(actual) if actual == sha256 => format!("SHA-256 {sha256}"),
                        Some(_) => return ToolResult::error("Destination reported a different checksum"),
                        None => "legacy destination did not verify SHA-256".to_string(),
                    };
                    let bytes = write_data
                        .get("bytes_written")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    state
                        .db
                        .log_audit(&principal.user_id, dst_dev, "transfer", true, ms)
                        .await;
                    ToolResult::text(format!(
                        "Transferred '{}' ({}) -> '{}' ({}) ({} bytes, {})",
                        src_path, src_dev, dst_path, dst_dev, bytes, integrity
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
            if let Some((slug, suffix)) = ext::split_tool_name(tool_name) {
                if let Some(ext_row) = state.db.get_extension_by_slug(slug).await {
                    if !ext::visible_to(&ext_row, principal.is_admin()) {
                        return ToolResult::error("Extension requires administrator access.");
                    }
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
                    let capable: Vec<_> = list
                        .iter()
                        .filter(|d| {
                            d.allows_tool(tool_name)
                                && d.tools.iter().any(|t| {
                                    t.name == tool_name
                                        || matches!(
                                            (tool_name, t.name.as_str()),
                                            ("files", "fs_list")
                                                | ("read", "fs_read")
                                                | ("write", "fs_write")
                                                | ("run", "shell_exec")
                                                | ("info", "sys_info")
                                        )
                                })
                        })
                        .collect();
                    if capable.len() == 1 {
                        capable[0].device_id.clone()
                    } else if list.len() == 1 {
                        list[0].device_id.clone()
                    } else {
                        return ToolResult::error(
                            "Multiple or zero machines support this tool. Specify the 'device' parameter (call 'devices' first).",
                        );
                    }
                }
            };

            let timeout_secs = match tool_name {
                "run" | "shell_exec" | "download" | "browser" => 310,
                _ => 60,
            };

            let result = state
                .registry
                .invoke_on_device(
                    &principal.user_id,
                    principal.is_admin(),
                    &device_id,
                    tool_name,
                    args,
                    timeout_secs,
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
                        let meta = match data.as_object() {
                            Some(obj) => {
                                let mut m = obj.clone();
                                m.remove("image_base64");
                                m.remove("mime_type");
                                Value::Object(m)
                            }
                            None => json!({}),
                        };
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
