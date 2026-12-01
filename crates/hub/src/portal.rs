use crate::auth;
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
pub struct AuthFormReq {
    pub email: String,
    pub password: String,
}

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

#[derive(Debug, Deserialize)]
pub struct RevokeRequest {
    pub device_id: String,
}

/// Register a new Email + Password account (`POST /api/auth/register`).
/// The first registered account automatically becomes `admin`.
pub async fn register_user(
    State(state): State<AppState>,
    Json(req): Json<AuthFormReq>,
) -> impl IntoResponse {
    if !state.config.open_signup {
        let count = state.db.count_users().await.unwrap_or(1);
        if count > 0 {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "ok": false, "error": "Public registration is disabled." })),
            );
        }
    }

    let email = req.email.trim().to_lowercase();
    if !email.contains('@') || email.len() < 5 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Please enter a valid email address." })),
        );
    }

    let hash = match auth::hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e.to_string() })),
            );
        }
    };

    let user = match state.db.create_user(&email, &hash).await {
        Ok(u) => u,
        Err(_) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "ok": false, "error": "An account with this email already exists." })),
            );
        }
    };

    match state.db.create_session(&user.id, "web", 30).await {
        Ok(token) => (
            StatusCode::CREATED,
            Json(json!({
                "ok": true,
                "token": token,
                "user": { "id": user.id, "email": user.email, "role": user.role }
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Sign in with Email + Password (`POST /api/auth/login`).
pub async fn login_user(
    State(state): State<AppState>,
    Json(req): Json<AuthFormReq>,
) -> impl IntoResponse {
    let user = match state.db.find_user_by_email(&req.email).await {
        Ok(Some(u)) if auth::verify_password(&req.password, &u.password_hash) => u,
        _ => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "ok": false, "error": "Invalid email or password." })),
            );
        }
    };

    match state.db.create_session(&user.id, "web", 30).await {
        Ok(token) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "token": token,
                "user": { "id": user.id, "email": user.email, "role": user.role }
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Sign out & revoke current session token (`POST /api/auth/logout`).
pub async fn logout_user(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    if let Some(tok) = auth::extract_bearer(&headers) {
        let _ = state.db.delete_session(&tok).await;
    }
    Json(json!({ "ok": true }))
}

/// Starts a pairing session from a PC Agent (`POST /api/pair/request`).
pub async fn request_pair(
    State(state): State<AppState>,
    Json(req): Json<PairRequest>,
) -> impl IntoResponse {
    let session = state
        .pairs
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
    match state.pairs.poll_code(&code).await {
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

/// Approves a pairing code and permanently binds the device to the logged-in user in PostgreSQL.
pub async fn approve_pair(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ApproveRequest>,
) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    };

    match state
        .pairs
        .approve_code(&req.code, &principal.user_id, &state.db)
        .await
    {
        Ok(Some(s)) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "code": s.code,
                "device_id": s.device_id,
                "approved": s.approved
            })),
        ),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Pairing code not found" })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Revokes a paired device permanently in PostgreSQL and removes it from live registry.
pub async fn revoke_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RevokeRequest>,
) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    };

    match state
        .db
        .revoke_device(&principal.user_id, &req.device_id, principal.is_admin())
        .await
    {
        Ok(_) => {
            state.registry.unregister(&req.device_id).await;
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "revoked": req.device_id })),
            )
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Returns recent audit logs for the authenticated user (`GET /api/audit`).
pub async fn audit_logs(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    };

    match state
        .db
        .list_audit_logs(&principal.user_id, principal.is_admin())
        .await
    {
        Ok(logs) => (StatusCode::OK, Json(json!({ "ok": true, "logs": logs }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Status endpoint (`GET /api/status`). Zero metadata leaked to unauthenticated callers.
pub async fn status_api(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        let user_count = state.db.count_users().await.unwrap_or(0);
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "authenticated": false,
                "hub": "pluxa",
                "version": "0.2.0",
                "open_signup": state.config.open_signup || user_count == 0,
                "mcp_endpoint": format!("{}/mcp", state.config.public_url),
            })),
        );
    };

    let devices = state
        .registry
        .list_devices_for(&principal.user_id, principal.is_admin())
        .await;
    let paired = state
        .db
        .list_paired_devices(&principal.user_id, principal.is_admin())
        .await
        .unwrap_or_default();
    let pending = state.pairs.list_pending().await;

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "authenticated": true,
            "hub": "pluxa",
            "version": "0.2.0",
            "user": principal,
            "mcp_endpoint": format!("{}/mcp", state.config.public_url),
            "nine_router_url": state.config.router_url,
            "research_url": state.config.research_url,
            "online_devices": devices,
            "paired_devices": paired,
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
