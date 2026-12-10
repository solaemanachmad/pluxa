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
        map.retain(|_, entries| {
            entries.retain(|&ts| ts > cutoff);
            !entries.is_empty()
        });
        if !map.contains_key(key) && map.len() >= 10_000 {
            return false;
        }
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
    let trusted = std::env::var("PLUXA_TRUSTED_PROXY").ok().and_then(|value| value.parse::<std::net::IpAddr>().ok());
    client_ip_with_proxy(req, trusted)
}

fn client_ip_with_proxy(req: &Request, trusted: Option<std::net::IpAddr>) -> String {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|info| info.0.ip());
    if peer.is_some() && peer == trusted {
    if let Some(xff) = req
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
    {
        if let Some(first) = xff.split(',').next_back() {
            let trimmed = first.trim();
            if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
                return ip.to_string();
            }
        }
    }
    }
    peer.map(|ip| ip.to_string()).unwrap_or_else(|| "unknown".to_string())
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
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' https://fonts.gstatic.com; img-src 'self' data: blob:; frame-src 'self' blob:; object-src 'self' blob:; connect-src 'self' wss: https:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'"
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
    if let Some((bucket, requests)) = rate_policy(req.uri().path()) {
        let key = format!("{bucket}:{}", client_ip(&req));
        if !limiter.allow(&key, requests, 60).await {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "60")],
                Json(json!({
                    "ok": false,
                    "error": "Too many requests. Please wait a minute before retrying."
                })),
            )
                .into_response();
        }
    }

    next.run(req).await
}

fn rate_policy(path: &str) -> Option<(&'static str, usize)> {
    if path.starts_with("/api/pair/poll/") {
        // A healthy agent polls every two seconds. Keep those polls away from login and approval.
        return Some(("pair-poll", 60));
    }
    if path.starts_with("/api/auth/")
        || path.starts_with("/api/account/")
        || path.starts_with("/api/pair/")
        || path.starts_with("/oauth/")
    {
        return Some(("sensitive", 20));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn rate_limit_rejects_excess_requests() {
        let limiter = RateLimit::new();
        assert!(limiter.allow("test", 2, 60).await);
        assert!(limiter.allow("test", 2, 60).await);
        assert!(!limiter.allow("test", 2, 60).await);
        assert!(limiter.allow("other", 2, 60).await);
    }
    #[tokio::test]
    async fn pairing_poll_does_not_exhaust_sensitive_request_budget() {
        let limiter = RateLimit::new();
        let (poll, limit) = rate_policy("/api/pair/poll/PLX-fixture").unwrap();
        let poll_key = format!("{poll}:192.0.2.42");
        for _ in 0..limit {
            assert!(limiter.allow(&poll_key, limit, 60).await);
        }
        assert!(!limiter.allow(&poll_key, limit, 60).await);
        for path in ["/api/pair/request", "/api/pair/approve", "/api/auth/login"] {
            let (bucket, limit) = rate_policy(path).unwrap();
            assert_ne!(bucket, poll);
            assert!(limiter.allow(&format!("{bucket}:192.0.2.42"), limit, 60).await);
        }
    }

    #[tokio::test]
    async fn expired_buckets_are_removed() {
        let limiter = RateLimit::new();
        limiter.buckets.lock().await.insert("old".into(), vec![Instant::now() - Duration::from_secs(120)]);
        assert!(limiter.allow("new", 2, 60).await);
        assert!(!limiter.buckets.lock().await.contains_key("old"));
    }
}

#[cfg(test)]
mod proxy_tests {
    use super::*;
    fn request() -> Request {
        let mut req = Request::new(axum::body::Body::empty());
        req.extensions_mut().insert(axum::extract::ConnectInfo("192.0.2.1:1234".parse::<std::net::SocketAddr>().unwrap()));
        req.headers_mut().insert("x-forwarded-for", HeaderValue::from_static("203.0.113.5, 198.51.100.7"));
        req
    }
    #[test]
    fn untrusted_forwarded_header_is_ignored() {
        assert_eq!(client_ip_with_proxy(&request(), None), "192.0.2.1");
        assert_eq!(client_ip_with_proxy(&request(), Some("192.0.2.2".parse().unwrap())), "192.0.2.1");
    }
    #[test]
    fn trusted_proxy_uses_nearest_forwarded_address() {
        assert_eq!(client_ip_with_proxy(&request(), Some("192.0.2.1".parse().unwrap())), "198.51.100.7");
    }
}
