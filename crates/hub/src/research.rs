use crate::auth;
use crate::ext;
use crate::AppState;
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, HeaderMap, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use reqwest::Client;
use serde_json::json;
use std::time::Duration;

fn derive_base_url(endpoint: &str) -> String {
    let trimmed = endpoint.trim().trim_end_matches('/');
    if let Some(stripped) = trimmed.strip_suffix("/mcp") {
        stripped.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

fn validate_proxy_path(raw: &str) -> Option<String> {
    let clean = raw.trim_start_matches('/');
    if clean.is_empty() || clean.len() > 256 {
        return None;
    }
    if clean.contains("..")
        || clean.contains('\\')
        || clean.contains("://")
        || clean.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return None;
    }
    Some(clean.to_string())
}

fn json_error(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "ok": false, "error": msg.into() })),
    )
        .into_response()
}

/// Reports whether the `research` extension is registered, enabled, and reachable (`GET /api/research/status`).
pub async fn status(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return json_error(StatusCode::UNAUTHORIZED, "Unauthorized");
    };

    let Some(row) = state.db.get_extension_by_slug("research").await else {
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "configured": false,
                "enabled": false,
                "online": false,
                "can_manage": principal.is_admin(),
                "suggested_endpoint": format!("{}/mcp", state.config.research_url.trim_end_matches('/')),
            })),
        )
            .into_response();
    };

    if !ext::visible_to(&row, principal.is_admin()) {
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "configured": false,
                "enabled": false,
                "online": false,
                "can_manage": false,
            })),
        )
            .into_response();
    }

    let online = if row.enabled {
        ext::check_health(&row).await
    } else {
        false
    };

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "configured": true,
            "slug": row.slug,
            "name": row.name,
            "endpoint": row.endpoint,
            "has_token": row.has_token,
            "enabled": row.enabled,
            "online": online,
            "can_manage": principal.is_admin(),
        })),
    )
        .into_response()
}

/// Authenticated reverse proxy to the registered `research` extension's `/api/research/*` routes.
pub async fn proxy(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Path(path): Path<String>,
    body: Bytes,
) -> Response {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return json_error(StatusCode::UNAUTHORIZED, "Unauthorized");
    };

    let Some(clean_path) = validate_proxy_path(&path) else {
        return json_error(StatusCode::BAD_REQUEST, "Invalid research API path.");
    };

    let Some(row) = state.db.get_extension_by_slug("research").await else {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Research extension is not configured.",
        );
    };
    if !ext::visible_to(&row, principal.is_admin()) {
        return json_error(StatusCode::FORBIDDEN, "Research extension is restricted.");
    }
    if !row.enabled {
        return json_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Research extension is disabled.",
        );
    }

    let base = derive_base_url(&row.endpoint);
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return json_error(StatusCode::BAD_GATEWAY, "Invalid research extension endpoint.");
    }

    let mut target = format!("{base}/api/research/{clean_path}");
    if let Some(q) = uri.query() {
        if !q.is_empty() {
            target.push('?');
            target.push_str(q);
        }
    }

    let req_method = match reqwest::Method::from_bytes(method.as_str().as_bytes()) {
        Ok(m) => m,
        Err(_) => return json_error(StatusCode::METHOD_NOT_ALLOWED, "Unsupported HTTP method."),
    };

    let timeout_secs = if clean_path.contains("ingest")
        || clean_path.contains("upload")
        || clean_path.contains("search")
        || clean_path.contains("compile")
    {
        90
    } else {
        30
    };

    let client = Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .unwrap_or_else(|_| Client::new());

    let mut req = client.request(req_method, &target);
    if !row.token.trim().is_empty() {
        req = req.bearer_auth(row.token.trim());
    }
    if let Some(ct) = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
        req = req.header(header::CONTENT_TYPE, ct);
    }
    if let Some(accept) = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()) {
        req = req.header(header::ACCEPT, accept);
    }
    if !body.is_empty() {
        req = req.body(body);
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(err) => {
            tracing::warn!(%err, target = %target, "Research extension request failed");
            return json_error(
                StatusCode::BAD_GATEWAY,
                "Could not reach the Research service.",
            );
        }
    };

    let status_code =
        StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_string();

    let payload = match resp.bytes().await {
        Ok(b) => b,
        Err(_) => {
            return json_error(
                StatusCode::BAD_GATEWAY,
                "Failed reading response from Research service.",
            );
        }
    };

    Response::builder()
        .status(status_code)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(payload))
        .unwrap_or_else(|_| json_error(StatusCode::INTERNAL_SERVER_ERROR, "Response build error"))
}

#[derive(Debug, serde::Deserialize)]
pub struct RemindReq {
    pub title: String,
    #[serde(default)]
    pub venue: String,
    #[serde(default)]
    pub round: String,
    #[serde(default)]
    pub deadline: String,
    #[serde(default)]
    pub open_reviews: usize,
    #[serde(default)]
    pub total_reviews: usize,
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Sends a manuscript revision reminder email to the signed-in user (`POST /api/research/remind`).
pub async fn remind(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RemindReq>,
) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return json_error(StatusCode::UNAUTHORIZED, "Unauthorized");
    };

    if state.config.resend_api_key.trim().is_empty() {
        return json_error(
            StatusCode::BAD_REQUEST,
            "Email delivery is not configured on this server (RESEND_API_KEY is empty).",
        );
    }

    let to_email = principal.email.trim();
    if !to_email.contains('@') {
        return json_error(
            StatusCode::BAD_REQUEST,
            "No valid email address found on your Pluxa account.",
        );
    }

    let title = escape_html(req.title.trim());
    let venue = if req.venue.trim().is_empty() {
        "Not set".to_string()
    } else {
        escape_html(req.venue.trim())
    };
    let round = if req.round.trim().is_empty() {
        "R1".to_string()
    } else {
        escape_html(req.round.trim())
    };
    let deadline = if req.deadline.trim().is_empty() {
        "No deadline set".to_string()
    } else {
        escape_html(req.deadline.trim())
    };

    let subject = format!("[Pluxa Research] Revision reminder: {}", req.title.trim());
    let body_html = format!(
        r#"<p style="margin:0 0 12px">Manuscript: <strong>{title}</strong></p>
<p style="margin:0 0 6px">Venue: {venue}</p>
<p style="margin:0 0 6px">Round: <code>{round}</code></p>
<p style="margin:0 0 6px">Deadline: <strong>{deadline}</strong></p>
<p style="margin:0 0 16px">Reviewer comments remaining: <strong>{}</strong> of {}</p>
<a href="{}/console?tab=research" style="display:inline-block;padding:10px 16px;background:#f4f4f5;color:#09090b;text-decoration:none;border-radius:8px;font-weight:600;font-size:13px">Open Research Studio</a>"#,
        req.open_reviews,
        req.total_reviews,
        state.config.public_url.trim_end_matches('/'),
    );

    match crate::mail::send_notice(
        &state.config.resend_api_key,
        &state.config.mail_from,
        to_email,
        &subject,
        "Manuscript Revision Reminder",
        &body_html,
    )
    .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "sent_to": to_email })),
        )
            .into_response(),
        Err(err) => json_error(
            StatusCode::BAD_GATEWAY,
            format!("Failed sending reminder email: {err}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{derive_base_url, validate_proxy_path};

    #[test]
    fn derives_base_url_from_mcp_endpoint() {
        assert_eq!(
            derive_base_url("https://research.pluxa.tech/mcp"),
            "https://research.pluxa.tech"
        );
        assert_eq!(
            derive_base_url("http://pluxa-research:8000/mcp/"),
            "http://pluxa-research:8000"
        );
        assert_eq!(
            derive_base_url("https://research.pluxa.tech/"),
            "https://research.pluxa.tech"
        );
    }

    #[test]
    fn validates_proxy_path_against_traversal_and_injection() {
        assert_eq!(validate_proxy_path("papers"), Some("papers".to_string()));
        assert_eq!(
            validate_proxy_path("/papers/42/bibtex"),
            Some("papers/42/bibtex".to_string())
        );
        assert_eq!(validate_proxy_path(""), None);
        assert_eq!(validate_proxy_path("../health"), None);
        assert_eq!(validate_proxy_path("papers/../../secret"), None);
        assert_eq!(validate_proxy_path("http://evil.com/x"), None);
        assert_eq!(validate_proxy_path("papers\r\nX-Test: 1"), None);
    }
}
