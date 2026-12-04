use axum::http::Request;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tower_http::LatencyUnit;
use tracing::{Level, Span};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

pub fn init() -> Option<SdkTracerProvider> {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("hub=info,axum=info"));

    let endpoint = std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(_endpoint) = endpoint {
        if let Ok(exporter) = opentelemetry_otlp::SpanExporter::builder()
            .with_http()
            .build()
        {
            let provider = SdkTracerProvider::builder()
                .with_batch_exporter(exporter)
                .build();
            let tracer = provider.tracer("pluxa-hub");
            tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer())
                .with(tracing_opentelemetry::layer().with_tracer(tracer))
                .init();
            return Some(provider);
        }
    }

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .init();
    None
}

pub fn http_layer() -> TraceLayer<
    tower_http::classify::SharedClassifier<tower_http::classify::ServerErrorsAsFailures>,
    impl Fn(&Request<axum::body::Body>) -> Span + Clone,
> {
    TraceLayer::new_for_http()
        .make_span_with(|req: &Request<axum::body::Body>| {
            let path = redact_uri(req.uri());
            tracing::info_span!(
                "http",
                method = %req.method(),
                path = %path,
            )
        })
        .on_response(
            DefaultOnResponse::new()
                .level(Level::DEBUG)
                .latency_unit(LatencyUnit::Millis),
        )
}

pub fn redact_uri(uri: &axum::http::Uri) -> String {
    let path = uri.path();
    let Some(query) = uri.query() else {
        return path.to_string();
    };
    let clean: Vec<String> = query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| match part.split_once('=') {
            Some((key, _)) if is_secret(key) => format!("{key}=[REDACTED]"),
            Some((key, val)) => format!("{key}={}", redact_text(val)),
            None => part.to_string(),
        })
        .collect();
    if clean.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", clean.join("&"))
    }
}

pub fn redact_text(input: &str) -> String {
    if input.starts_with("plx_") || input.starts_with("Bearer ") || input.starts_with("bearer ") {
        "[REDACTED]".to_string()
    } else {
        input.to_string()
    }
}

fn is_secret(key: &str) -> bool {
    matches!(
        key.to_ascii_lowercase().as_str(),
        "token"
            | "access_token"
            | "refresh_token"
            | "code"
            | "secret"
            | "claim_secret"
            | "client_secret"
            | "code_verifier"
            | "password"
            | "authorization"
    )
}

#[cfg(test)]
mod tests {
    use super::{redact_text, redact_uri};
    use axum::http::Uri;

    #[test]
    fn redacts_sensitive_query_params_and_tokens() {
        let uri: Uri = "/oauth/authorize?client_id=abc&code=secret123&token=plx_xyz&state=ok"
            .parse()
            .unwrap();
        assert_eq!(
            redact_uri(&uri),
            "/oauth/authorize?client_id=abc&code=[REDACTED]&token=[REDACTED]&state=ok"
        );
        assert_eq!(redact_text("plx_abc123"), "[REDACTED]");
        assert_eq!(redact_text("Bearer secret"), "[REDACTED]");
        assert_eq!(redact_text("normal"), "normal");
    }
}
