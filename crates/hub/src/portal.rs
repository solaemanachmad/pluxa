use crate::AppState;
use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse},
    Json,
};
use proto::AccessMode;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
pub struct PairRequest {
    pub device_id: String,
    pub os: String,
    pub mode: AccessMode,
}

#[derive(Debug, Deserialize)]
pub struct ApproveRequest {
    pub code: String,
}

fn is_authorized(headers: &HeaderMap, state: &AppState) -> bool {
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

/// Starts a pairing session from a PC Agent (`POST /api/pair/request`).
pub async fn request_pair(
    State(state): State<AppState>,
    Json(req): Json<PairRequest>,
) -> impl IntoResponse {
    let session = state
        .auth
        .create_pair_code(req.device_id, req.os, req.mode)
        .await;
    Json(json!({
        "ok": true,
        "code": session.code,
        "approve_url": format!("{}/", state.config.public_url),
    }))
}

/// Polled by a PC Agent waiting for user approval (`GET /api/pair/poll/:code`).
pub async fn poll_pair(
    State(state): State<AppState>,
    Path(code): Path<String>,
) -> impl IntoResponse {
    match state.auth.poll_code(&code).await {
        Some(s) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "approved": s.approved,
                "token": s.issued_token,
            })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Pairing code not found" })),
        ),
    }
}

/// Approves a pairing code from the web dashboard (`POST /api/pair/approve`).
pub async fn approve_pair(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ApproveRequest>,
) -> impl IntoResponse {
    if !is_authorized(&headers, &state) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Invalid Master Token" })),
        );
    }

    match state.auth.approve_code(&req.code).await {
        Some(s) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "code": s.code,
                "device_id": s.device_id,
                "approved": s.approved
            })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Pairing code not found" })),
        ),
    }
}

/// Status endpoint (`GET /api/status`).
/// Unauthenticated requests ONLY receive public health & version (zero device metadata leaked!).
/// Authenticated requests receive the private fleet list and pending pairing codes.
pub async fn status_api(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let authed = is_authorized(&headers, &state);
    if !authed {
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "authenticated": false,
                "hub": "pluxa",
                "version": "0.1.0",
                "mcp_endpoint": format!("{}/mcp", state.config.public_url),
            })),
        );
    }

    let devices = state.registry.list_devices().await;
    let pending = state.auth.list_pending().await;
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "authenticated": true,
            "hub": "pluxa",
            "version": "0.1.0",
            "mcp_endpoint": format!("{}/mcp", state.config.public_url),
            "nine_router_url": state.config.router_url,
            "online_devices": devices,
            "pending_pairs": pending,
        })),
    )
}

pub async fn index_page() -> Html<&'static str> {
    Html(include_str!("../../../web/dist/index.html"))
}

pub async fn style_css() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../../../web/dist/style.css"),
    )
}

pub async fn app_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../../../web/dist/app.js"),
    )
}

pub async fn install_ps1(State(state): State<AppState>) -> impl IntoResponse {
    let script = include_str!("../../../web/install.ps1")
        .replace("__HUB_URL__", &state.config.public_url);
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        script,
    )
}

pub async fn install_sh(State(state): State<AppState>) -> impl IntoResponse {
    let script = include_str!("../../../web/install.sh")
        .replace("__HUB_URL__", &state.config.public_url);
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        script,
    )
}

pub async fn download_win_agent() -> impl IntoResponse {
    match tokio::fs::read("/usr/local/share/pluxa/agent.exe").await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Windows agent binary not bundled").into_response(),
    }
}

pub async fn download_linux_agent() -> impl IntoResponse {
    match tokio::fs::read("/usr/local/bin/agent").await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Linux agent binary not found").into_response(),
    }
}
