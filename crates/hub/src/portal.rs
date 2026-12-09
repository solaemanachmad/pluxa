use crate::auth;
use crate::ext;
use crate::mail;
use crate::totp;
use crate::AppState;
use axum::{
    extract::{Path, Query, State},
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
    #[serde(default)]
    pub code: String,
}

#[derive(Debug, Deserialize)]
pub struct ProfileReq {
    pub username: String,
}

#[derive(Debug, Deserialize)]
pub struct PasswordReq {
    pub current: String,
    pub next: String,
}

#[derive(Debug, Deserialize)]
pub struct TotpVerifyReq {
    pub code: String,
}

#[derive(Debug, Deserialize)]
pub struct TotpDisableReq {
    pub password: String,
    pub code: String,
}

#[derive(Debug, Deserialize)]
pub struct RevokeSessionReq {
    pub id: String,
}

#[derive(Debug, Deserialize)]
pub struct VerifyEmailReq {
    pub email: String,
    pub otp: String,
}

#[derive(Debug, Deserialize)]
pub struct ForgotReq {
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct ResetReq {
    pub email: String,
    pub otp: String,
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

#[derive(Debug, Deserialize)]
pub struct RenameRequest {
    pub device_id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct QrQuery {
    pub text: String,
}

pub async fn qr_code_api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<QrQuery>,
) -> impl IntoResponse {
    if auth::resolve_principal(&headers, &state.db, &state.config.master_token)
        .await
        .is_none()
    {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    }
    let text = q.text.trim();
    if text.is_empty() || text.len() > 512 {
        return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": "Invalid QR text" })));
    }
    match totp::qr_data_uri(text) {
        Some(uri) => (StatusCode::OK, Json(json!({ "ok": true, "qr_data_uri": uri }))),
        None => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": "Failed to generate QR" }))),
    }
}

fn default_extension_admin_only() -> bool {
    true
}

#[derive(Debug, Deserialize)]
pub struct CreateExtensionReq {
    pub slug: String,
    pub name: String,
    pub endpoint: String,
    #[serde(default)]
    pub health_url: String,
    #[serde(default)]
    pub token: String,
    #[serde(default = "default_extension_admin_only")]
    pub admin_only: bool,
}

#[derive(Debug, Deserialize)]
pub struct ToggleExtensionReq {
    pub slug: String,
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct TokenExtensionReq {
    pub slug: String,
    pub token: String,
}

#[derive(Debug, Deserialize)]
pub struct DeleteExtensionReq {
    pub slug: String,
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

    let user = match state.db.create_user(&email, &hash, state.config.open_signup).await {
        Ok(Some(user)) => user,
        Ok(None) => return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Public registration is disabled." }))),
        Err(_) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({ "ok": false, "error": "An account with this email already exists." })),
            );
        }
    };

    // If Resend API key is configured, require 6-digit Email OTP verification before granting a session
    if !state.config.resend_api_key.is_empty() {
        let otp = mail::generate_otp();
        if let Err(e) = state.db.set_email_otp(&user.id, &otp, 10).await {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e.to_string() })),
            );
        }
        if let Err(e) = mail::send_otp(
            &state.config.resend_api_key,
            &state.config.mail_from,
            &user.email,
            "Verify your Pluxa account",
            "Verify your email address",
            &otp,
        )
        .await
        {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": format!("Failed sending verification email: {}", e) })),
            );
        }
        return (
            StatusCode::CREATED,
            Json(json!({
                "ok": true,
                "verify_required": true,
                "email": user.email,
                "message": "Verification code sent to your email."
            })),
        );
    }

    // Fallback when RESEND_API_KEY is not configured yet
    if let Err(error) = state.db.mark_email_verified(&user.id).await {
        tracing::error!(%error, "Could not verify initial account");
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": "Account verification failed." })));
    }
    match state.db.create_session(&user.id, "web", 30).await {
        Ok(token) => (
            StatusCode::CREATED,
            Json(json!({
                "ok": true,
                "token": token,
                "user": auth::principal_from_user(user)
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Verify 6-digit Email OTP sent via Resend (`POST /api/auth/verify`).
pub async fn verify_email(
    State(state): State<AppState>,
    Json(req): Json<VerifyEmailReq>,
) -> impl IntoResponse {
    let user = match state.db.verify_email_otp(&req.email, &req.otp).await {
        Ok(Some(u)) => u,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "Invalid or expired 6-digit verification code." })),
            );
        }
    };

    match state.db.create_session(&user.id, "web", 30).await {
        Ok(token) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "token": token,
                "user": auth::principal_from_user(user)
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Request a 6-digit password reset code via Resend (`POST /api/auth/forgot`).
pub async fn forgot_password(
    State(state): State<AppState>,
    Json(req): Json<ForgotReq>,
) -> impl IntoResponse {
    if state.config.resend_api_key.is_empty() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "Email delivery (Resend) is not configured yet." })),
        );
    }

    if let Ok(Some(user)) = state.db.find_user_by_email(&req.email).await {
        let otp = mail::generate_otp();
        if state.db.set_email_otp(&user.id, &otp, 10).await.is_ok() {
            let _ = mail::send_otp(
                &state.config.resend_api_key,
                &state.config.mail_from,
                &user.email,
                "Reset your Pluxa password",
                "Password reset code",
                &otp,
            )
            .await;
        }
    }

    // Generic message prevents email enumeration (OWASP A07)
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "message": "If an account exists for that email, a 6-digit reset code has been sent."
        })),
    )
}

/// Complete password reset with 6-digit Email OTP (`POST /api/auth/reset`).
pub async fn reset_password(
    State(state): State<AppState>,
    Json(req): Json<ResetReq>,
) -> impl IntoResponse {
    let new_hash = match auth::hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": e.to_string() })),
            );
        }
    };

    match state
        .db
        .consume_reset_otp(&req.email, &req.otp, &new_hash)
        .await
    {
        Ok(Some(_)) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "message": "Password updated. Please sign in with your new password." })),
        ),
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Invalid or expired reset code." })),
        ),
    }
}

/// Sign in with Email + Password (+ 6-digit TOTP 2FA if enabled) (`POST /api/auth/login`).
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

    if !state.config.resend_api_key.is_empty() && !user.email_verified {
        let otp = mail::generate_otp();
        let _ = state.db.set_email_otp(&user.id, &otp, 10).await;
        let _ = mail::send_otp(
            &state.config.resend_api_key,
            &state.config.mail_from,
            &user.email,
            "Verify your Pluxa account",
            "Verify your email address",
            &otp,
        )
        .await;
        return (
            StatusCode::OK,
            Json(json!({
                "ok": false,
                "verify_required": true,
                "email": user.email,
                "error": "Email not verified yet. A fresh 6-digit code was sent to your inbox."
            })),
        );
    }

    if user.totp_enabled {
        if req.code.trim().is_empty() {
            return (
                StatusCode::OK,
                Json(json!({
                    "ok": false,
                    "totp_required": true,
                    "error": "Enter the 6-digit code from your authenticator app."
                })),
            );
        }
        let valid = user
            .totp_secret
            .as_deref()
            .map(|sec| totp::verify_code(sec, &req.code))
            .unwrap_or(false);
        if !valid {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "ok": false,
                    "totp_required": true,
                    "error": "Invalid 2FA authenticator code."
                })),
            );
        }
    }

    match state.db.create_session(&user.id, "web", 30).await {
        Ok(token) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "token": token,
                "user": auth::principal_from_user(user)
            })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Update account username (`POST /api/account/profile`).
pub async fn update_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ProfileReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    let clean = req.username.trim();
    if clean.len() < 2 || clean.len() > 32 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Username must be 2 to 32 characters." })),
        );
    }
    match state.db.update_username(&p.user_id, clean).await {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true, "username": clean }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Change account password and revoke other active sessions (`POST /api/account/password`).
pub async fn change_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PasswordReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    let Ok(Some(user)) = state.db.find_user_by_id(&p.user_id).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "User not found" })));
    };
    if !auth::verify_password(&req.current, &user.password_hash) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Current password is incorrect." })),
        );
    }
    let new_hash = match auth::hash_password(&req.next) {
        Ok(h) => h,
        Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e.to_string() }))),
    };
    let current_tok = auth::extract_bearer(&headers);
    match state
        .db
        .update_password(&user.id, &new_hash, current_tok.as_deref())
        .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "message": "Password updated. Other sessions revoked." })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Generate a new TOTP 2FA secret + local SVG QR code (`POST /api/account/totp/setup`).
pub async fn totp_setup(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    if p.user_id == "system" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Sign in with your email account to configure 2FA." })),
        );
    }
    let secret = totp::generate_secret();
    if let Err(e) = state.db.set_totp_pending(&p.user_id, &secret).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        );
    }
    let uri = totp::otpauth_uri(&p.email, &secret);
    let qr = totp::qr_data_uri(&uri).unwrap_or_default();
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "secret": secret,
            "uri": uri,
            "qr": qr
        })),
    )
}

/// Verify 6-digit TOTP code and enable 2FA (`POST /api/account/totp/verify`).
pub async fn totp_verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TotpVerifyReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    let Ok(Some(user)) = state.db.find_user_by_id(&p.user_id).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "User not found" })));
    };
    let valid = user
        .totp_secret
        .as_deref()
        .map(|sec| totp::verify_code(sec, &req.code))
        .unwrap_or(false);
    if !valid {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Invalid 6-digit code. Check your authenticator app time and try again." })),
        );
    }
    match state.db.enable_totp(&user.id).await {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true, "totp_enabled": true }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Disable 2FA after confirming current password + 6-digit code (`POST /api/account/totp/disable`).
pub async fn totp_disable(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TotpDisableReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    let Ok(Some(user)) = state.db.find_user_by_id(&p.user_id).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "User not found" })));
    };
    if !auth::verify_password(&req.password, &user.password_hash) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Password is incorrect." })),
        );
    }
    let valid = user
        .totp_secret
        .as_deref()
        .map(|sec| totp::verify_code(sec, &req.code))
        .unwrap_or(false);
    if !valid {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Invalid 6-digit 2FA code." })),
        );
    }
    match state.db.disable_totp(&user.id).await {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true, "totp_enabled": false }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// List active sessions for the signed-in user (`GET /api/account/sessions`).
pub async fn list_sessions(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    match state.db.list_sessions(&p.user_id).await {
        Ok(sessions) => (StatusCode::OK, Json(json!({ "ok": true, "sessions": sessions }))),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

/// Revoke a specific session by its prefix (`POST /api/account/sessions/revoke`).
pub async fn revoke_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RevokeSessionReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    match state.db.revoke_session_prefix(&p.user_id, &req.id).await {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true }))),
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
        "claim_secret": session.claim_secret,
        "approve_url": format!("{}/console#pair={}", state.config.public_url, session.code),
    }))
}

/// Returns the pending device details to a signed-in user who has the pairing code.
pub async fn preview_pair(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ApproveRequest>,
) -> impl IntoResponse {
    if auth::resolve_principal(&headers, &state.db, &state.config.master_token)
        .await
        .is_none()
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    }
    match state.pairs.preview_code(&req.code).await {
        Some(session) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "device_id": session.device_id,
                "os": session.os,
                "mode": session.mode,
            })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Pairing code expired, was already approved, or was not found." })),
        ),
    }
}

/// Polled by a PC Agent waiting for user approval (`GET /api/pair/poll/:code`).
pub async fn poll_pair(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let claim_secret = headers.get("x-pluxa-pair-claim").and_then(|value| value.to_str().ok()).unwrap_or_default();
    match state.pairs.poll_code(&code, claim_secret).await {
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
        .revoke_device(&principal.user_id, &req.device_id, false)
        .await
    {
        Ok(updated) => {
            let disconnected = state.registry
                .unregister_for(&req.device_id, &principal.user_id, principal.is_admin())
                .await;
            if updated == 0 && !disconnected {
                return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Device not found or access denied." })));
            }
            if let Err(err) = state.db.reconcile_pty(&principal.user_id, &req.device_id, None).await {
                tracing::warn!(%err, "Could not expire revoked terminal records");
            }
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

/// Renames a machine's display name / alias without changing its underlying hostname or token.
pub async fn rename_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RenameRequest>,
) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    };

    let clean = req.name.trim();
    if clean.is_empty() || clean.len() > 64 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Name must be between 1 and 64 characters." })),
        );
    }

    let db_updated = state
        .db
        .rename_device(&principal.user_id, &req.device_id, clean, false)
        .await
        .unwrap_or(0);
    let live_updated = state
        .registry
        .rename(&principal.user_id, principal.is_admin(), &req.device_id, clean)
        .await;

    if db_updated == 0 && !live_updated {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Device not found or access denied." })),
        );
    }

    (
        StatusCode::OK,
        Json(json!({ "ok": true, "device_id": req.device_id, "name": clean })),
    )
}

/// Lists all registered pluggable MCP extensions with live health & tool count (`GET /api/extensions`).
pub async fn list_extensions(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Some(principal) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    };

    let rows = match state.db.list_extensions().await {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e.to_string() })),
            );
        }
    };

    let mut out = Vec::with_capacity(rows.len());
    for r in rows.into_iter().filter(|r| ext::visible_to(r, principal.is_admin())) {
        let online = ext::check_health(&r).await;
        let tool_count = if r.enabled && online {
            ext::list_remote_tools(&r).await.map(|t| t.len()).unwrap_or(0)
        } else {
            0
        };
        out.push(json!({
            "id": r.id,
            "slug": r.slug,
            "name": r.name,
            "endpoint": r.endpoint,
            "health_url": r.health_url,
            "has_token": r.has_token,
            "admin_only": r.admin_only,
            "enabled": r.enabled,
            "online": online,
            "tool_count": tool_count,
            "created_at": r.created_at,
        }));
    }

    (StatusCode::OK, Json(json!({ "ok": true, "extensions": out })))
}

/// Registers a new pluggable MCP extension (`POST /api/extensions`, admin only).
pub async fn create_extension(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateExtensionReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    if !p.is_admin() {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Admin access required." })));
    }

    let slug: String = req
        .slug
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(32)
        .collect();
    let name = req.name.trim();
    let endpoint = req.endpoint.trim();

    if slug.len() < 2 || name.is_empty() || (!endpoint.starts_with("http://") && !endpoint.starts_with("https://")) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Valid slug, name, and http(s) MCP endpoint are required." })),
        );
    }

    match state
        .db
        .create_extension(&slug, name, endpoint, req.health_url.trim(), req.token.trim(), req.admin_only)
        .await
    {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true, "slug": slug }))),
        Err(e) => (StatusCode::CONFLICT, Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

/// Plugs in or unplugs an extension (`POST /api/extensions/toggle`, admin only).
pub async fn toggle_extension(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ToggleExtensionReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    if !p.is_admin() {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Admin access required." })));
    }

    match state.db.toggle_extension(req.slug.trim(), req.enabled).await {
        Ok(0) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Extension not found." }))),
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true, "slug": req.slug, "enabled": req.enabled }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

/// Updates an extension's bearer token (`POST /api/extensions/token`, admin only).
pub async fn update_extension_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<TokenExtensionReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    if !p.is_admin() {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Admin access required." })));
    }

    match state.db.update_extension_token(req.slug.trim(), req.token.trim()).await {
        Ok(0) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Extension not found." }))),
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))),
    }
}

/// Deletes an extension (`POST /api/extensions/delete`, admin only).
pub async fn delete_extension(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<DeleteExtensionReq>,
) -> impl IntoResponse {
    let Some(p) = auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "ok": false, "error": "Unauthorized" })));
    };
    if !p.is_admin() {
        return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "Admin access required." })));
    }

    match state.db.delete_extension(req.slug.trim()).await {
        Ok(0) => (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "Extension not found." }))),
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": e.to_string() }))),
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
        .list_audit_logs(&principal.user_id, principal.is_super_admin())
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
        .list_paired_devices(&principal.user_id, false)
        .await
        .unwrap_or_default();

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
        })),
    )
}

pub async fn index_page() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-cache")],
        Html(include_str!("../../../web/dist/index.html")),
    )
}

pub async fn style_css() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        include_str!("../../../web/dist/style.css"),
    )
}

include!(concat!(env!("OUT_DIR"), "/web_chunks.rs"));

pub async fn app_js() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        include_str!("../../../web/dist/app.js"),
    )
}

pub async fn chunk_js(Path(name): Path<String>) -> impl IntoResponse {
    if let Some(body) = get_chunk(&name) {
        (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            body,
        )
            .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct InstallQuery {
    pub name: Option<String>,
    pub mode: Option<String>,
    pub dir: Option<String>,
    pub ephemeral: Option<String>,
    pub update: Option<String>,
}

fn sanitize_name(v: Option<&str>) -> String {
    v.unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .take(64)
        .collect()
}

fn sanitize_mode(v: Option<&str>) -> &'static str {
    match v.map(str::trim) {
        Some("readonly") => "readonly",
        Some("workspace") => "workspace",
        Some("full") => "full",
        _ => "",
    }
}

fn sanitize_dir(v: Option<&str>) -> String {
    v.unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | '\\' | ':' | ' ')
        })
        .take(160)
        .collect()
}

fn render_install(template: &str, hub_url: &str, q: &InstallQuery) -> String {
    let eph = matches!(q.ephemeral.as_deref().map(str::trim), Some("1" | "true"));
    let upd = matches!(q.update.as_deref().map(str::trim), Some("1" | "true"));
    template
        .replace("__HUB_URL__", hub_url)
        .replace("__NAME__", &sanitize_name(q.name.as_deref()))
        .replace("__MODE__", sanitize_mode(q.mode.as_deref()))
        .replace("__DIR__", &sanitize_dir(q.dir.as_deref()))
        .replace("__EPHEMERAL__", if eph { "1" } else { "" })
        .replace("__UPDATE__", if upd { "1" } else { "" })
}

pub async fn install_ps1(
    State(state): State<AppState>,
    Query(q): Query<InstallQuery>,
) -> impl IntoResponse {
    let script = render_install(include_str!("../../../web/install.ps1"), &state.config.public_url, &q);
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        script,
    )
}

pub async fn install_sh(
    State(state): State<AppState>,
    Query(q): Query<InstallQuery>,
) -> impl IntoResponse {
    let script = render_install(include_str!("../../../web/install.sh"), &state.config.public_url, &q);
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

pub async fn download_macos_arm64_agent() -> impl IntoResponse {
    match tokio::fs::read("/usr/local/share/pluxa/agent-macos-arm64").await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "macOS arm64 agent binary not bundled").into_response(),
    }
}

pub async fn download_macos_amd64_agent() -> impl IntoResponse {
    match tokio::fs::read("/usr/local/share/pluxa/agent-macos-amd64").await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "macOS amd64 agent binary not bundled").into_response(),
    }
}
