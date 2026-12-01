use axum::{
    extract::{Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Constant-time byte comparison to prevent timing side-channel attacks (OWASP A02).
pub fn constant_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// SHA-256 hex digest for storing opaque session & device tokens safely at rest.
pub fn token_hash(raw: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    let out = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in out {
        hex.push_str(&format!("{:02x}", b));
    }
    hex
}

/// Sliding-window per-IP rate limiter for auth, pairing, and OAuth endpoints (OWASP A07).
#[derive(Clone, Default)]
pub struct RateLimit {
    buckets: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
}

impl RateLimit {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn allow(&self, key: &str, max_req: usize, window_secs: u64) -> bool {
        let now = Instant::now();
        let cutoff = now - Duration::from_secs(window_secs);
        let mut map = self.buckets.lock().await;
        let list = map.entry(key.to_string()).or_default();
        list.retain(|&ts| ts > cutoff);
        if list.len() >= max_req {
            return false;
        }
        list.push(now);
        true
    }
}

/// Extracts client IP from reverse proxy headers (Caddy sets X-Forwarded-For).
pub fn client_ip(req: &Request) -> String {
    if let Some(xff) = req
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
    {
        if let Some(first) = xff.split(',').next() {
            let trimmed = first.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    "local".to_string()
}

/// Middleware enforcing OWASP security headers on every response (OWASP A03 / A05).
pub async fn headers(req: Request, next: Next) -> Response {
    let is_oauth = req.uri().path().starts_with("/oauth/");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000; includeSubDomains"),
    );
    h.insert(
        header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    let csp = if is_oauth {
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com; img-src 'self' data:; connect-src 'self' wss: https:; frame-ancestors 'none'; base-uri 'self'; form-action 'self' https: http://localhost:* http://127.0.0.1:*"
    } else {
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com; img-src 'self' data:; connect-src 'self' wss: https:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'"
    };
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(csp),
    );
    res
}

/// Middleware applying strict per-IP rate limiting to sensitive auth/pairing routes.
pub async fn throttle(
    State(limiter): State<RateLimit>,
    req: Request,
    next: Next,
) -> Response {
    let ip = client_ip(&req);
    let path = req.uri().path();
    let is_sensitive = path.starts_with("/api/auth/")
        || path.starts_with("/api/account/")
        || path.starts_with("/api/pair/")
        || path.starts_with("/oauth/");

    if is_sensitive && !limiter.allow(&ip, 20, 60).await {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "error": "Too many requests. Please wait a minute before retrying."
            })),
        )
            .into_response();
    }

    next.run(req).await
}
