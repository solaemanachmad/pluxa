use crate::auth::verify_password;
use crate::db::OAuthCodeRecord;
use crate::totp;
use crate::AppState;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Redirect},
    Form, Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// RFC 9728 — OAuth 2.0 Protected Resource Metadata (required by ChatGPT & Claude.ai Web MCP)
pub async fn protected_resource(State(state): State<AppState>) -> Json<Value> {
    let base = &state.config.public_url;
    Json(json!({
        "resource": format!("{}/mcp", base),
        "resource_name": "Pluxa",
        "resource_documentation": base,
        "authorization_servers": [base],
        "bearer_methods_supported": ["header"],
        "scopes_supported": ["mcp:tools", "devices:read", "devices:write"]
    }))
}

/// RFC 8414 — OAuth 2.0 Authorization Server Metadata
pub async fn auth_server_metadata(State(state): State<AppState>) -> Json<Value> {
    let base = &state.config.public_url;
    Json(json!({
        "issuer": base,
        "service_documentation": base,
        "authorization_endpoint": format!("{}/oauth/authorize", base),
        "token_endpoint": format!("{}/oauth/token", base),
        "registration_endpoint": format!("{}/oauth/register", base),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "token_endpoint_auth_methods_supported": ["none"],
        "code_challenge_methods_supported": ["S256"],
        "scopes_supported": ["mcp:tools", "devices:read", "devices:write"]
    }))
}

#[derive(Debug, Deserialize)]
pub struct RegisterClientReq {
    #[serde(default = "default_client_name")]
    pub client_name: String,
    pub redirect_uris: Vec<String>,
}

fn default_client_name() -> String {
    "MCP AI Client".to_string()
}

/// RFC 7591 — Dynamic Client Registration (called automatically by ChatGPT & Claude.ai)
pub async fn register_client(
    State(state): State<AppState>,
    Json(req): Json<RegisterClientReq>,
) -> impl IntoResponse {
    if req.redirect_uris.is_empty() || !req.redirect_uris.iter().all(|uri| valid_redirect(uri)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_redirect_uri" })),
        );
    }

    let client_id = format!("plxc_{}", Uuid::new_v4().simple());
    let uris_val = serde_json::to_value(&req.redirect_uris).unwrap_or_else(|_| json!([]));
    if let Err(e) = state
        .db
        .create_oauth_client(&client_id, &req.client_name, uris_val)
        .await
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "server_error", "error_description": e.to_string() })),
        );
    }

    (
        StatusCode::CREATED,
        Json(json!({
            "client_id": client_id,
            "client_name": req.client_name,
            "redirect_uris": req.redirect_uris,
            "grant_types": ["authorization_code"],
            "response_types": ["code"],
            "token_endpoint_auth_method": "none"
        })),
    )
}

#[derive(Debug, Deserialize)]
pub struct AuthorizeQuery {
    #[serde(default = "default_response_type")]
    pub response_type: String,
    pub client_id: String,
    pub redirect_uri: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub code_challenge: String,
    #[serde(default = "default_s256")]
    pub code_challenge_method: String,
}

fn default_response_type() -> String {
    "code".to_string()
}

fn default_s256() -> String {
    "S256".to_string()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn render_consent_page(q: &AuthorizeQuery, client_name: &str, error: Option<&str>) -> Html<String> {
    let err_block = match error {
        Some(msg) => format!(
            r#"<div style="background:rgba(239,68,68,0.12);border:1px solid rgba(239,68,68,0.3);color:#f87171;padding:10px 12px;border-radius:7px;font-size:13px;margin-bottom:14px">{}</div>"#,
            html_escape(msg)
        ),
        None => String::new(),
    };

    let page = format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width,initial-scale=1" />
  <title>Authorize {client} — Pluxa</title>
  <style>
    * {{ box-sizing: border-box; }}
    body {{ margin:0; font-family:Inter,system-ui,-apple-system,sans-serif; background:#09090b; color:#f4f4f5; min-height:100vh; display:flex; align-items:center; justify-content:center; padding:20px; }}
    .card {{ width:100%; max-width:410px; background:#111115; border:1px solid #24242c; border-radius:12px; padding:28px; box-shadow:0 10px 35px rgba(0,0,0,0.5); }}
    .brand {{ display:inline-flex; align-items:center; gap:9px; font-weight:600; font-size:14px; margin-bottom:20px; }}
    .mark {{ width:24px; height:24px; border-radius:6px; background:#fafafa; color:#09090b; display:inline-flex; align-items:center; justify-content:center; font-family:monospace; font-weight:700; }}
    h1 {{ margin:0 0 6px; font-size:19px; letter-spacing:-0.02em; }}
    p {{ margin:0 0 20px; color:#a1a1aa; font-size:13px; line-height:1.5; }}
    label {{ display:block; font-size:12px; color:#a1a1aa; margin-bottom:6px; }}
    input {{ width:100%; background:#09090b; border:1px solid #24242c; border-radius:7px; padding:9px 11px; color:#f4f4f5; font-size:13.5px; margin-bottom:14px; outline:none; }}
    input:focus {{ border-color:#a1a1aa; }}
    button {{ width:100%; background:#fafafa; color:#09090b; border:none; border-radius:7px; padding:10px; font-size:13.5px; font-weight:600; cursor:pointer; }}
    button:hover {{ background:#e4e4e7; }}
    .scope {{ background:#0c0c0f; border:1px solid #24242c; border-radius:8px; padding:10px 12px; font-size:12px; color:#a1a1aa; margin-bottom:18px; }}
  </style>
</head>
<body>
  <div class="card">
    <div class="brand"><span class="mark">P</span><span>pluxa</span></div>
    <h1>Authorize {client}</h1>
    <p>Sign in with your Pluxa account to grant this AI assistant access to your connected machines.</p>
    <div class="scope">Permissions: List online machines, inspect files, and execute tools under each machine's local policy mode.</div>
    {err}
    <form method="POST" action="/oauth/authorize">
      <input type="hidden" name="client_id" value="{client_id}" />
      <input type="hidden" name="redirect_uri" value="{redirect_uri}" />
      <input type="hidden" name="state" value="{state}" />
      <input type="hidden" name="code_challenge" value="{challenge}" />
      <input type="hidden" name="code_challenge_method" value="{method}" />
      <label for="email">Email</label>
      <input id="email" name="email" type="email" required placeholder="you@example.com" autocomplete="email" />
      <label for="password">Password</label>
      <input id="password" name="password" type="password" required placeholder="••••••••" autocomplete="current-password" />
      <label for="totp">2FA Code (if enabled)</label>
      <input id="totp" name="totp" type="text" inputmode="numeric" pattern="[0-9]*" maxlength="6" placeholder="6-digit authenticator code" autocomplete="one-time-code" />
      <button type="submit">Sign In &amp; Authorize</button>
    </form>
  </div>
</body>
</html>"#,
        client = html_escape(client_name),
        err = err_block,
        client_id = html_escape(&q.client_id),
        redirect_uri = html_escape(&q.redirect_uri),
        state = html_escape(&q.state),
        challenge = html_escape(&q.code_challenge),
        method = html_escape(&q.code_challenge_method),
    );
    Html(page)
}

/// GET /oauth/authorize — Displays the Pluxa Email Sign-In & AI Authorization screen (strict client check)
pub async fn authorize_get(
    State(state): State<AppState>,
    Query(q): Query<AuthorizeQuery>,
) -> impl IntoResponse {
    if q.response_type != "code" {
        return (StatusCode::BAD_REQUEST, "Unsupported response type").into_response();
    }
    if !valid_redirect(&q.redirect_uri)
        || !valid_challenge(&q.code_challenge, &q.code_challenge_method)
    {
        return (
            StatusCode::BAD_REQUEST,
            "Valid redirect URI and PKCE S256 required",
        )
            .into_response();
    }
    match state.db.get_oauth_client(&q.client_id).await {
        Ok(Some((name, uris))) => {
            let allowed = uris
                .as_array()
                .map(|arr| arr.iter().any(|u| u.as_str() == Some(&q.redirect_uri)))
                .unwrap_or(false);
            if !allowed {
                return (
                    StatusCode::BAD_REQUEST,
                    render_consent_page(&q, &name, Some("Unregistered redirect_uri.")),
                )
                    .into_response();
            }
            render_consent_page(&q, &name, None).into_response()
        }
        _ => (
            StatusCode::BAD_REQUEST,
            render_consent_page(
                &q,
                "Unknown Client",
                Some("Unknown or unregistered OAuth client_id."),
            ),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct AuthorizeForm {
    #[serde(default = "default_response_type")]
    pub response_type: String,
    pub client_id: String,
    pub redirect_uri: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub code_challenge: String,
    #[serde(default = "default_s256")]
    pub code_challenge_method: String,
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub totp: String,
}

/// POST /oauth/authorize — Authenticates user email+password, creates PKCE code, redirects to AI client
pub async fn authorize_post(
    State(state): State<AppState>,
    Form(form): Form<AuthorizeForm>,
) -> impl IntoResponse {
    let q = AuthorizeQuery {
        response_type: form.response_type,
        client_id: form.client_id.clone(),
        redirect_uri: form.redirect_uri.clone(),
        state: form.state.clone(),
        code_challenge: form.code_challenge.clone(),
        code_challenge_method: form.code_challenge_method.clone(),
    };

    if q.response_type != "code" {
        return (StatusCode::BAD_REQUEST, "Unsupported response type").into_response();
    }
    if !valid_redirect(&q.redirect_uri)
        || !valid_challenge(&q.code_challenge, &q.code_challenge_method)
    {
        return (
            StatusCode::BAD_REQUEST,
            "Valid redirect URI and PKCE S256 required",
        )
            .into_response();
    }
    let client_name = match state.db.get_oauth_client(&form.client_id).await {
        Ok(Some((name, uris))) => {
            let allowed = uris
                .as_array()
                .map(|arr| arr.iter().any(|u| u.as_str() == Some(&form.redirect_uri)))
                .unwrap_or(false);
            if !allowed {
                return (
                    StatusCode::BAD_REQUEST,
                    render_consent_page(&q, &name, Some("Invalid redirect_uri for this client.")),
                )
                    .into_response();
            }
            name
        }
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                render_consent_page(
                    &q,
                    "Unknown Client",
                    Some("Unknown or unregistered OAuth client_id."),
                ),
            )
                .into_response();
        }
    };

    let user = match state.db.find_user_by_email(&form.email).await {
        Ok(Some(u)) if verify_password(&form.password, &u.password_hash) => u,
        _ => {
            return render_consent_page(&q, &client_name, Some("Invalid email or password."))
                .into_response();
        }
    };

    if !user.email_verified {
        return render_consent_page(
            &q,
            &client_name,
            Some("Verify your email address before authorizing a client."),
        )
        .into_response();
    }

    if user.totp_enabled {
        let valid = user
            .totp_secret
            .as_deref()
            .map(|sec| totp::verify_code(sec, &form.totp))
            .unwrap_or(false);
        if !valid {
            return render_consent_page(
                &q,
                &client_name,
                Some("Valid 6-digit 2FA authenticator code required."),
            )
            .into_response();
        }
    }

    let code = format!("plxauth_{}", Uuid::new_v4().simple());
    let rec = OAuthCodeRecord {
        code: code.clone(),
        client_id: form.client_id,
        user_id: user.id,
        redirect_uri: form.redirect_uri.clone(),
        code_challenge: form.code_challenge,
        code_challenge_method: form.code_challenge_method,
        expires_at: Utc::now() + Duration::minutes(5),
    };

    if let Err(e) = state.db.save_oauth_code(&rec).await {
        return render_consent_page(&q, &client_name, Some(&format!("Server error: {}", e)))
            .into_response();
    }

    let mut target = match url::Url::parse(&form.redirect_uri) {
        Ok(u) => u,
        Err(_) => {
            return render_consent_page(&q, &client_name, Some("Malformed redirect_uri."))
                .into_response();
        }
    };
    {
        let mut pairs = target.query_pairs_mut();
        pairs.append_pair("code", &code);
        if !form.state.is_empty() {
            pairs.append_pair("state", &form.state);
        }
    }

    Redirect::to(target.as_str()).into_response()
}

#[derive(Debug, Deserialize)]
pub struct TokenRequest {
    pub grant_type: String,
    pub code: String,
    pub client_id: String,
    #[serde(default)]
    pub redirect_uri: String,
    #[serde(default)]
    pub code_verifier: String,
}

/// POST /oauth/token — Exchanges authorization code + PKCE S256 verifier for a Bearer access token
pub async fn token_exchange(
    State(state): State<AppState>,
    Form(req): Form<TokenRequest>,
) -> impl IntoResponse {
    if req.grant_type != "authorization_code" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "unsupported_grant_type" })),
        );
    }

    if !valid_verifier(&req.code_verifier) || !valid_redirect(&req.redirect_uri) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        );
    }

    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(req.code_verifier.as_bytes()));
    match state
        .db
        .exchange_oauth_code(&req.code, &req.client_id, &req.redirect_uri, &challenge)
        .await
    {
        Ok(Some(access_token)) => (
            StatusCode::OK,
            Json(json!({
                "access_token": access_token,
                "token_type": "Bearer",
                "expires_in": 2592000,
                "scope": "mcp:tools devices:read devices:write"
            })),
        ),
        Ok(None) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        ),
        Err(error) => {
            tracing::error!(%error, "OAuth token exchange failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "server_error" })),
            )
        }
    }
}

fn valid_redirect(value: &str) -> bool {
    let Ok(uri) = url::Url::parse(value) else {
        return false;
    };
    uri.fragment().is_none()
        && uri.username().is_empty()
        && uri.password().is_none()
        && (uri.scheme() == "https" && uri.host_str().is_some()
            || uri.scheme() == "http" && matches!(uri.host_str(), Some("127.0.0.1" | "[::1]")))
}
fn valid_challenge(value: &str, method: &str) -> bool {
    method == "S256"
        && value.len() == 43
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn valid_verifier(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~'))
}
#[cfg(test)]
mod security_tests {
    use super::*;
    #[test]
    fn redirect_policy() {
        assert!(valid_redirect("https://example.com/callback"));
        assert!(valid_redirect("http://127.0.0.1:1234/callback"));
        assert!(!valid_redirect("http://example.com/callback"));
        assert!(!valid_redirect("https://example.com/callback#fragment"));
    }
    #[test]
    fn pkce_policy() {
        assert!(valid_challenge(&"a".repeat(43), "S256"));
        assert!(!valid_challenge("", "S256"));
        assert!(!valid_challenge(&"a".repeat(43), "plain"));
        assert!(!valid_verifier("short"));
        assert!(valid_verifier(&"a".repeat(43)));
    }
}
