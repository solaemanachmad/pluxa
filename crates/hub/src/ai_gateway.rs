use crate::{
    auth::{self, AuthPrincipal},
    AppState,
};
use anyhow::{anyhow, ensure, Result};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use rand_core::{OsRng, RngCore};
use reqwest::StatusCode as ReqStatus;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx_core::{query::query, row::Row};
use std::time::Duration;
use url::Url;
use uuid::Uuid;

type ApiResponse = (StatusCode, Json<Value>);

fn err_resp(status: StatusCode, message: &str) -> ApiResponse {
    (status, Json(json!({ "ok": false, "error": message })))
}

fn openai_err(status: StatusCode, message: &str, code: &str) -> axum::response::Response {
    (
        status,
        Json(json!({
            "error": {
                "message": message,
                "type": "pluxa_gateway_error",
                "code": code,
            }
        })),
    )
        .into_response()
}

pub struct ProviderPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub default_model: &'static str,
    pub embed_model: &'static str,
    pub default_role: &'static str,
}

pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "openrouter",
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api/v1",
        default_model: "openai/gpt-oss-120b",
        embed_model: "",
        default_role: "chat",
    },
    ProviderPreset {
        id: "groq",
        name: "Groq",
        base_url: "https://api.groq.com/openai/v1",
        default_model: "openai/gpt-oss-120b",
        embed_model: "",
        default_role: "chat",
    },
    ProviderPreset {
        id: "gemini",
        name: "Google Gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
        default_model: "gemini-2.5-flash",
        embed_model: "gemini-embedding-001",
        default_role: "embed",
    },
    ProviderPreset {
        id: "openai",
        name: "OpenAI",
        base_url: "https://api.openai.com/v1",
        default_model: "gpt-4o-mini",
        embed_model: "text-embedding-3-small",
        default_role: "both",
    },
    ProviderPreset {
        id: "deepseek",
        name: "DeepSeek",
        base_url: "https://api.deepseek.com/v1",
        default_model: "deepseek-chat",
        embed_model: "",
        default_role: "chat",
    },
    ProviderPreset {
        id: "qwen",
        name: "Qwen / DashScope",
        base_url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        default_model: "qwen-plus",
        embed_model: "text-embedding-v3",
        default_role: "both",
    },
    ProviderPreset {
        id: "custom",
        name: "Custom / Router",
        base_url: "",
        default_model: "",
        embed_model: "",
        default_role: "both",
    },
];

fn find_preset(id: &str) -> Option<&'static ProviderPreset> {
    let norm = id.trim().to_ascii_lowercase();
    PRESETS.iter().find(|p| p.id == norm)
}

fn storage_key(state: &AppState) -> LessSafeKey {
    if let Ok(raw) = STANDARD.decode(std::env::var("PLUXA_KAGGLE_STORAGE_KEY").unwrap_or_default())
    {
        if let Ok(unbound) = UnboundKey::new(&AES_256_GCM, &raw) {
            return LessSafeKey::new(unbound);
        }
    }
    let digest = Sha256::digest(state.config.master_token.as_bytes());
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &digest).expect("sha256 is 32 bytes"))
}

fn aad(owner: &str, id: &str) -> String {
    format!("pluxa-ai-v1:{owner}:{id}")
}

fn seal(key: &LessSafeKey, owner: &str, id: &str, secret: &str) -> Result<Vec<u8>> {
    let mut nonce = [0u8; 12];
    OsRng.try_fill_bytes(&mut nonce)?;
    let mut bytes = secret.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad(owner, id).as_bytes()),
        &mut bytes,
    )
    .map_err(|_| anyhow!("Could not encrypt API key"))?;
    Ok([nonce.as_slice(), bytes.as_slice()].concat())
}

fn unseal(key: &LessSafeKey, owner: &str, id: &str, mut bytes: Vec<u8>) -> Result<String> {
    let (nonce, ciphertext) = bytes
        .split_at_mut_checked(12)
        .ok_or_else(|| anyhow!("Invalid encrypted API key"))?;
    let nonce =
        Nonce::try_assume_unique_for_key(nonce).map_err(|_| anyhow!("Invalid token nonce"))?;
    let plain = key
        .open_in_place(nonce, Aad::from(aad(owner, id).as_bytes()), ciphertext)
        .map_err(|_| anyhow!("Could not decrypt API key"))?;
    Ok(String::from_utf8(plain.to_vec())?)
}

fn valid_label(label: &str) -> bool {
    !label.is_empty() && label.len() <= 64 && !label.chars().any(char::is_control)
}

fn valid_role(role: &str) -> bool {
    matches!(role, "chat" | "embed" | "both")
}

fn normalize_base_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    ensure!(!trimmed.is_empty(), "Provider base URL is required.");
    let parsed = Url::parse(trimmed).map_err(|_| anyhow!("Invalid provider base URL."))?;
    ensure!(
        matches!(parsed.scheme(), "http" | "https"),
        "Provider base URL must start with http:// or https://."
    );
    ensure!(
        parsed.host_str().is_some(),
        "Provider base URL must include a host."
    );
    Ok(trimmed.to_string())
}

fn pick_unique_label(base: &str, existing: &[String]) -> String {
    let trimmed = base.trim();
    let base_clean = if trimmed.is_empty() { "AI Account" } else { trimmed };
    let candidate = base_clean.chars().take(64).collect::<String>();
    if !existing.iter().any(|l| l == &candidate) {
        return candidate;
    }
    for n in 2..=99 {
        let suffix = format!(" {n}");
        let max_base = 64usize.saturating_sub(suffix.len());
        let next = format!(
            "{}{}",
            base_clean.chars().take(max_base).collect::<String>(),
            suffix
        );
        if !existing.iter().any(|l| l == &next) {
            return next;
        }
    }
    candidate
}

fn http_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Pluxa-Hub/0.2")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn apply_provider_headers(
    mut req: reqwest::RequestBuilder,
    provider: &str,
    api_key: &str,
) -> reqwest::RequestBuilder {
    req = req.bearer_auth(api_key);
    if provider == "openrouter" {
        req = req
            .header("HTTP-Referer", "https://pluxa.tech")
            .header("X-Title", "Pluxa");
    }
    req
}

async fn verify_provider_key(provider: &str, base_url: &str, api_key: &str) -> Result<String> {
    let client = http_client(15);
    let url = if provider == "openrouter" {
        format!("{base_url}/key")
    } else {
        format!("{base_url}/models")
    };
    let resp = apply_provider_headers(client.get(&url), provider, api_key)
        .send()
        .await
        .map_err(|_| anyhow!("Could not reach provider at {base_url}."))?;
    let status = resp.status();
    if status == ReqStatus::UNAUTHORIZED || status == ReqStatus::FORBIDDEN {
        return Err(anyhow!("Provider rejected the API key (HTTP {status})."));
    }
    if status == ReqStatus::BAD_REQUEST && provider == "gemini" {
        let txt = resp.text().await.unwrap_or_default();
        if txt.to_ascii_lowercase().contains("api_key_invalid")
            || txt.to_ascii_lowercase().contains("api key not valid")
        {
            return Err(anyhow!("Google Gemini rejected the API key."));
        }
    }
    if status.is_success() {
        return Ok("verified".to_string());
    }
    if provider == "custom" && status == ReqStatus::NOT_FOUND {
        return Ok("reachable (no /models endpoint)".to_string());
    }
    Err(anyhow!(
        "Provider returned HTTP {} during verification.",
        status
    ))
}

#[derive(Debug, Clone)]
struct Candidate {
    id: String,
    label: String,
    provider: String,
    base_url: String,
    api_key: String,
    default_model: String,
    embed_model: String,
    priority: i32,
}

fn should_failover(status: ReqStatus) -> bool {
    matches!(
        status,
        ReqStatus::UNAUTHORIZED
            | ReqStatus::PAYMENT_REQUIRED
            | ReqStatus::FORBIDDEN
            | ReqStatus::REQUEST_TIMEOUT
            | ReqStatus::TOO_MANY_REQUESTS
    ) || status.is_server_error()
}

fn status_label(status: ReqStatus) -> String {
    match status {
        ReqStatus::TOO_MANY_REQUESTS => "rate_limited (429)".to_string(),
        ReqStatus::PAYMENT_REQUIRED => "quota_exceeded (402)".to_string(),
        ReqStatus::UNAUTHORIZED | ReqStatus::FORBIDDEN => format!("auth_error ({})", status.as_u16()),
        s if s.is_server_error() => format!("upstream_error ({})", s.as_u16()),
        s => format!("http_{}", s.as_u16()),
    }
}

fn order_candidates(
    mut candidates: Vec<Candidate>,
    requested_model: &str,
    for_embed: bool,
) -> Vec<Candidate> {
    let req = requested_model.trim();
    if req.is_empty() || req.eq_ignore_ascii_case("auto") || req.eq_ignore_ascii_case("default") {
        candidates.sort_by_key(|c| c.priority);
        return candidates;
    }
    let req_lower = req.to_ascii_lowercase();
    candidates.sort_by_key(|c| {
        let configured = if for_embed {
            &c.embed_model
        } else {
            &c.default_model
        };
        let exact = !configured.is_empty() && configured.eq_ignore_ascii_case(req);
        let provider_hint = req_lower.starts_with(&format!("{}/", c.provider))
            || (c.provider == "gemini" && req_lower.contains("gemini"))
            || (c.provider == "openai" && (req_lower.starts_with("gpt-") || req_lower.starts_with("text-embedding")));
        let rank = if exact {
            0
        } else if provider_hint {
            1
        } else {
            2
        };
        (rank, c.priority)
    });
    candidates
}

async fn execute_failover_request(
    candidates: &[Candidate],
    endpoint_suffix: &str,
    base_payload: &Value,
    for_embed: bool,
) -> Result<(Candidate, Value, Vec<(String, String)>), (StatusCode, String, Vec<(String, String)>)> {
    let client = http_client(90);
    let requested_model = base_payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let use_auto_model = requested_model.is_empty()
        || requested_model.eq_ignore_ascii_case("auto")
        || requested_model.eq_ignore_ascii_case("default");

    let mut errors: Vec<String> = Vec::new();
    let mut status_updates: Vec<(String, String)> = Vec::new();
    let mut last_status = StatusCode::BAD_GATEWAY;

    for cand in candidates {
        let model = if use_auto_model {
            if for_embed {
                cand.embed_model.trim()
            } else {
                cand.default_model.trim()
            }
        } else {
            requested_model
        };
        if model.is_empty() {
            continue;
        }

        let mut payload = base_payload.clone();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("model".to_string(), Value::String(model.to_string()));
        }

        let url = format!("{}/{endpoint_suffix}", cand.base_url.trim_end_matches('/'));
        let send_once = |body: &Value| {
            apply_provider_headers(client.post(&url), &cand.provider, &cand.api_key).json(body)
        };

        let mut resp = match send_once(&payload).send().await {
            Ok(r) => r,
            Err(err) => {
                errors.push(format!("{}: network error ({err})", cand.label));
                status_updates.push((cand.id.clone(), "network_error".to_string()));
                last_status = StatusCode::BAD_GATEWAY;
                continue;
            }
        };

        // Some OpenAI-compatible embedding providers reject the optional `dimensions` field with 400.
        if for_embed
            && resp.status() == ReqStatus::BAD_REQUEST
            && payload.get("dimensions").is_some()
        {
            if let Some(obj) = payload.as_object_mut() {
                obj.remove("dimensions");
            }
            if let Ok(retry_resp) = send_once(&payload).send().await {
                resp = retry_resp;
            }
        }

        let status = resp.status();
        if status.is_success() {
            match resp.json::<Value>().await {
                Ok(data) => return Ok((cand.clone(), data, status_updates)),
                Err(err) => {
                    errors.push(format!("{}: invalid JSON response ({err})", cand.label));
                    status_updates.push((cand.id.clone(), "invalid_json".to_string()));
                    last_status = StatusCode::BAD_GATEWAY;
                    continue;
                }
            }
        }

        let detail = resp.text().await.unwrap_or_default();
        let snippet: String = detail.chars().take(180).collect();
        let label_status = status_label(status);
        errors.push(format!("{} [{}]: {}", cand.label, label_status, snippet));
        status_updates.push((cand.id.clone(), label_status));
        last_status = StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);

        if should_failover(status) {
            continue;
        }
        // Non-failover client error (e.g. malformed prompt / unsupported parameter): stop immediately.
        return Err((last_status, errors.join(" | "), status_updates));
    }

    Err((
        if errors.is_empty() {
            StatusCode::SERVICE_UNAVAILABLE
        } else {
            last_status
        },
        if errors.is_empty() {
            "No enabled AI provider accounts match this request.".to_string()
        } else {
            format!("All AI provider accounts failed: {}", errors.join(" | "))
        },
        status_updates,
    ))
}

async fn principal(state: &AppState, headers: &HeaderMap) -> Option<AuthPrincipal> {
    auth::resolve_principal(headers, &state.db, &state.config.master_token).await
}

async fn gateway_principal(state: &AppState, headers: &HeaderMap) -> Option<AuthPrincipal> {
    auth::resolve_mcp_principal(headers, &state.db, &state.config.master_token).await
}

#[derive(Deserialize)]
pub struct CreateAiConn {
    #[serde(default)]
    pub label: String,
    pub provider: String,
    #[serde(default)]
    pub base_url: String,
    pub api_key: String,
    #[serde(default)]
    pub default_model: String,
    #[serde(default)]
    pub embed_model: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub skip_verify: bool,
}

#[derive(Deserialize)]
pub struct UpdateAiConn {
    pub label: Option<String>,
    pub provider: Option<String>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub default_model: Option<String>,
    pub embed_model: Option<String>,
    pub role: Option<String>,
    pub priority: Option<i32>,
    pub enabled: Option<bool>,
    #[serde(default)]
    pub skip_verify: bool,
}

fn presets_json() -> Vec<Value> {
    PRESETS
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "base_url": p.base_url,
                "default_model": p.default_model,
                "embed_model": p.embed_model,
                "default_role": p.default_role,
            })
        })
        .collect()
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to view AI providers.");
    };
    let rows = query(
        "SELECT id, label, provider, base_url, default_model, embed_model, role, priority, enabled, last_status, checked_at, created_at
         FROM ai_connections
         WHERE user_id = $1
         ORDER BY priority ASC, created_at ASC",
    )
    .bind(&user.user_id)
    .fetch_all(state.db.pool())
    .await;

    match rows {
        Ok(list) => {
            let connections: Vec<Value> = list
                .into_iter()
                .map(|r| {
                    json!({
                        "id": r.get::<String, _>("id"),
                        "label": r.get::<String, _>("label"),
                        "provider": r.get::<String, _>("provider"),
                        "base_url": r.get::<String, _>("base_url"),
                        "default_model": r.get::<String, _>("default_model"),
                        "embed_model": r.get::<String, _>("embed_model"),
                        "role": r.get::<String, _>("role"),
                        "priority": r.get::<i32, _>("priority"),
                        "enabled": r.get::<bool, _>("enabled"),
                        "last_status": r.get::<String, _>("last_status"),
                        "checked_at": r.get::<Option<DateTime<Utc>>, _>("checked_at"),
                        "created_at": r.get::<DateTime<Utc>, _>("created_at"),
                    })
                })
                .collect();
            let gateway_url = format!(
                "{}/api/ai/v1",
                state.config.public_url.trim_end_matches('/')
            );
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "gateway_url": gateway_url,
                    "presets": presets_json(),
                    "connections": connections,
                })),
            )
        }
        Err(_) => err_resp(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not load AI provider connections.",
        ),
    }
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateAiConn>,
) -> ApiResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to connect an AI provider.");
    };
    let provider_norm = input.provider.trim().to_ascii_lowercase();
    let Some(preset) = find_preset(&provider_norm) else {
        return err_resp(StatusCode::BAD_REQUEST, "Unsupported AI provider.");
    };

    let raw_key = input.api_key.trim();
    if raw_key.is_empty() || raw_key.len() > 1024 {
        return err_resp(StatusCode::BAD_REQUEST, "Provide a valid API key.");
    }

    let raw_base = if input.base_url.trim().is_empty() {
        preset.base_url
    } else {
        input.base_url.trim()
    };
    let base_url = match normalize_base_url(raw_base) {
        Ok(u) => u,
        Err(e) => return err_resp(StatusCode::BAD_REQUEST, &e.to_string()),
    };

    let role = if input.role.trim().is_empty() {
        preset.default_role.to_string()
    } else {
        input.role.trim().to_ascii_lowercase()
    };
    if !valid_role(&role) {
        return err_resp(StatusCode::BAD_REQUEST, "Role must be chat, embed, or both.");
    }

    let default_model = if input.default_model.trim().is_empty() && role != "embed" {
        preset.default_model.to_string()
    } else {
        input.default_model.trim().to_string()
    };
    let embed_model = if input.embed_model.trim().is_empty() && role != "chat" {
        preset.embed_model.to_string()
    } else {
        input.embed_model.trim().to_string()
    };

    let raw_label = input.label.trim();
    if !raw_label.is_empty() && !valid_label(raw_label) {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "Connection label must be up to 64 printable characters.",
        );
    }

    let last_status = if input.skip_verify {
        "saved".to_string()
    } else {
        match verify_provider_key(&provider_norm, &base_url, raw_key).await {
            Ok(s) => s,
            Err(e) => return err_resp(StatusCode::BAD_GATEWAY, &e.to_string()),
        }
    };

    let existing_labels: Vec<String> = query("SELECT label FROM ai_connections WHERE user_id = $1")
        .bind(&user.user_id)
        .fetch_all(state.db.pool())
        .await
        .map(|rows| rows.into_iter().map(|r| r.get::<String, _>("label")).collect())
        .unwrap_or_default();

    let label = if raw_label.is_empty() {
        pick_unique_label(preset.name, &existing_labels)
    } else {
        raw_label.to_string()
    };

    let priority = input
        .priority
        .unwrap_or((existing_labels.len() as i32) + 1)
        .clamp(1, 9999);
    let enabled = input.enabled.unwrap_or(true);
    let id = format!("ai_{}", Uuid::new_v4().simple());
    let key = storage_key(&state);
    let sealed = match seal(&key, &user.user_id, &id, raw_key) {
        Ok(b) => b,
        Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };

    let now = Utc::now();
    let res = query(
        "INSERT INTO ai_connections (id, user_id, label, provider, base_url, sealed_key, default_model, embed_model, role, priority, enabled, last_status, checked_at, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $13, $13)",
    )
    .bind(&id)
    .bind(&user.user_id)
    .bind(&label)
    .bind(&provider_norm)
    .bind(&base_url)
    .bind(&sealed)
    .bind(&default_model)
    .bind(&embed_model)
    .bind(&role)
    .bind(priority)
    .bind(enabled)
    .bind(&last_status)
    .bind(now)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(_) => (
            StatusCode::CREATED,
            Json(json!({
                "ok": true,
                "connection": {
                    "id": id,
                    "label": label,
                    "provider": provider_norm,
                    "base_url": base_url,
                    "default_model": default_model,
                    "embed_model": embed_model,
                    "role": role,
                    "priority": priority,
                    "enabled": enabled,
                    "last_status": last_status,
                    "checked_at": now,
                    "created_at": now,
                }
            })),
        ),
        Err(err) => {
            if err.to_string().contains("unique") || err.to_string().contains("duplicate") {
                err_resp(
                    StatusCode::CONFLICT,
                    "An AI provider with that label already exists.",
                )
            } else {
                err_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not save AI provider connection.",
                )
            }
        }
    }
}

pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<UpdateAiConn>,
) -> ApiResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to update AI providers.");
    };

    let row = query(
        "SELECT label, provider, base_url, sealed_key, default_model, embed_model, role, priority, enabled, last_status
         FROM ai_connections
         WHERE id = $1 AND user_id = $2",
    )
    .bind(&id)
    .bind(&user.user_id)
    .fetch_optional(state.db.pool())
    .await;

    let Ok(Some(existing)) = row else {
        return err_resp(StatusCode::NOT_FOUND, "AI provider connection not found.");
    };

    let label = match input.label {
        Some(l) => {
            let trimmed = l.trim().to_string();
            if !valid_label(&trimmed) {
                return err_resp(StatusCode::BAD_REQUEST, "Invalid connection label.");
            }
            trimmed
        }
        None => existing.get::<String, _>("label"),
    };
    let provider = match input.provider {
        Some(p) => {
            let norm = p.trim().to_ascii_lowercase();
            if find_preset(&norm).is_none() {
                return err_resp(StatusCode::BAD_REQUEST, "Unsupported AI provider.");
            }
            norm
        }
        None => existing.get::<String, _>("provider"),
    };
    let base_url = match input.base_url {
        Some(b) => match normalize_base_url(&b) {
            Ok(u) => u,
            Err(e) => return err_resp(StatusCode::BAD_REQUEST, &e.to_string()),
        },
        None => existing.get::<String, _>("base_url"),
    };
    let role = match input.role {
        Some(r) => {
            let norm = r.trim().to_ascii_lowercase();
            if !valid_role(&norm) {
                return err_resp(StatusCode::BAD_REQUEST, "Role must be chat, embed, or both.");
            }
            norm
        }
        None => existing.get::<String, _>("role"),
    };
    let default_model = input
        .default_model
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| existing.get::<String, _>("default_model"));
    let embed_model = input
        .embed_model
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| existing.get::<String, _>("embed_model"));
    let priority = input
        .priority
        .unwrap_or_else(|| existing.get::<i32, _>("priority"))
        .clamp(1, 9999);
    let enabled = input
        .enabled
        .unwrap_or_else(|| existing.get::<bool, _>("enabled"));

    let mut sealed: Vec<u8> = existing.get("sealed_key");
    let mut last_status: String = existing.get("last_status");
    let mut checked_at: Option<DateTime<Utc>> = None;

    if let Some(new_key) = input.api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        if new_key.len() > 1024 {
            return err_resp(StatusCode::BAD_REQUEST, "API key is too long.");
        }
        if !input.skip_verify {
            match verify_provider_key(&provider, &base_url, &new_key).await {
                Ok(s) => {
                    last_status = s;
                    checked_at = Some(Utc::now());
                }
                Err(e) => return err_resp(StatusCode::BAD_GATEWAY, &e.to_string()),
            }
        }
        let key = storage_key(&state);
        sealed = match seal(&key, &user.user_id, &id, &new_key) {
            Ok(b) => b,
            Err(e) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        };
    }

    let res = query(
        "UPDATE ai_connections
         SET label = $1, provider = $2, base_url = $3, sealed_key = $4,
             default_model = $5, embed_model = $6, role = $7, priority = $8,
             enabled = $9, last_status = $10,
             checked_at = COALESCE($11, checked_at),
             updated_at = NOW()
         WHERE id = $12 AND user_id = $13",
    )
    .bind(&label)
    .bind(&provider)
    .bind(&base_url)
    .bind(&sealed)
    .bind(&default_model)
    .bind(&embed_model)
    .bind(&role)
    .bind(priority)
    .bind(enabled)
    .bind(&last_status)
    .bind(checked_at)
    .bind(&id)
    .bind(&user.user_id)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(_) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(err) => {
            if err.to_string().contains("unique") || err.to_string().contains("duplicate") {
                err_resp(
                    StatusCode::CONFLICT,
                    "An AI provider with that label already exists.",
                )
            } else {
                err_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not update AI provider connection.",
                )
            }
        }
    }
}

pub async fn disconnect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to remove AI providers.");
    };
    let res = query("DELETE FROM ai_connections WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&user.user_id)
        .execute(state.db.pool())
        .await;
    match res {
        Ok(done) if done.rows_affected() > 0 => (StatusCode::OK, Json(json!({ "ok": true }))),
        Ok(_) => err_resp(StatusCode::NOT_FOUND, "AI provider connection not found."),
        Err(_) => err_resp(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not remove AI provider connection.",
        ),
    }
}

pub async fn test_connection(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to test AI providers.");
    };
    let row = query(
        "SELECT provider, base_url, sealed_key
         FROM ai_connections
         WHERE id = $1 AND user_id = $2",
    )
    .bind(&id)
    .bind(&user.user_id)
    .fetch_optional(state.db.pool())
    .await;
    let Ok(Some(r)) = row else {
        return err_resp(StatusCode::NOT_FOUND, "AI provider connection not found.");
    };
    let provider: String = r.get("provider");
    let base_url: String = r.get("base_url");
    let sealed: Vec<u8> = r.get("sealed_key");
    let key = storage_key(&state);
    let api_key = match unseal(&key, &user.user_id, &id, sealed) {
        Ok(k) => k,
        Err(_) => {
            return err_resp(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Stored API key could not be decrypted. Edit the account and re-enter the key.",
            );
        }
    };
    match verify_provider_key(&provider, &base_url, &api_key).await {
        Ok(status) => {
            let now = Utc::now();
            let _ = query(
                "UPDATE ai_connections SET last_status = $1, checked_at = $2, updated_at = $2 WHERE id = $3",
            )
            .bind(&status)
            .bind(now)
            .bind(&id)
            .execute(state.db.pool())
            .await;
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "status": status, "checked_at": now })),
            )
        }
        Err(e) => {
            let msg = e.to_string();
            let _ = query(
                "UPDATE ai_connections SET last_status = $1, updated_at = NOW() WHERE id = $2",
            )
            .bind(&msg)
            .bind(&id)
            .execute(state.db.pool())
            .await;
            err_resp(StatusCode::BAD_GATEWAY, &msg)
        }
    }
}

async fn load_candidates(
    state: &AppState,
    user: &AuthPrincipal,
    for_embed: bool,
) -> Result<Vec<Candidate>> {
    let role_filter = if for_embed {
        "role IN ('embed', 'both') AND embed_model <> ''"
    } else {
        "role IN ('chat', 'both') AND default_model <> ''"
    };

    let rows = if user.user_id == "system" {
        let sql = format!(
            "SELECT id, user_id, label, provider, base_url, sealed_key, default_model, embed_model, role, priority
             FROM ai_connections
             WHERE enabled = TRUE AND ({role_filter})
             ORDER BY priority ASC, created_at ASC"
        );
        query(&sql).fetch_all(state.db.pool()).await?
    } else {
        let sql = format!(
            "SELECT id, user_id, label, provider, base_url, sealed_key, default_model, embed_model, role, priority
             FROM ai_connections
             WHERE user_id = $1 AND enabled = TRUE AND ({role_filter})
             ORDER BY priority ASC, created_at ASC"
        );
        query(&sql)
            .bind(&user.user_id)
            .fetch_all(state.db.pool())
            .await?
    };

    let key = storage_key(state);
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let id: String = r.get("id");
        let owner: String = r.get("user_id");
        let sealed: Vec<u8> = r.get("sealed_key");
        let Ok(api_key) = unseal(&key, &owner, &id, sealed) else {
            continue;
        };
        out.push(Candidate {
            id,
            label: r.get("label"),
            provider: r.get("provider"),
            base_url: r.get("base_url"),
            api_key,
            default_model: r.get("default_model"),
            embed_model: r.get("embed_model"),
            priority: r.get("priority"),
        });
    }
    Ok(out)
}

pub async fn v1_models(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> axum::response::Response {
    let Some(user) = gateway_principal(&state, &headers).await else {
        return openai_err(StatusCode::UNAUTHORIZED, "Invalid Pluxa bearer token.", "unauthorized");
    };
    let rows = if user.user_id == "system" {
        query(
            "SELECT provider, default_model, embed_model, role
             FROM ai_connections
             WHERE enabled = TRUE
             ORDER BY priority ASC, created_at ASC",
        )
        .fetch_all(state.db.pool())
        .await
    } else {
        query(
            "SELECT provider, default_model, embed_model, role
             FROM ai_connections
             WHERE user_id = $1 AND enabled = TRUE
             ORDER BY priority ASC, created_at ASC",
        )
        .bind(&user.user_id)
        .fetch_all(state.db.pool())
        .await
    };

    let Ok(list) = rows else {
        return openai_err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Failed to load models.",
            "db_error",
        );
    };

    let mut seen = std::collections::HashSet::new();
    let mut data: Vec<Value> = Vec::new();
    for r in list {
        let provider: String = r.get("provider");
        let role: String = r.get("role");
        let chat_model: String = r.get("default_model");
        let embed_model: String = r.get("embed_model");
        if role != "embed" && !chat_model.is_empty() && seen.insert(chat_model.clone()) {
            data.push(json!({
                "id": chat_model,
                "object": "model",
                "owned_by": provider,
                "pluxa_role": "chat",
            }));
        }
        if role != "chat" && !embed_model.is_empty() && seen.insert(embed_model.clone()) {
            data.push(json!({
                "id": embed_model,
                "object": "model",
                "owned_by": provider,
                "pluxa_role": "embed",
            }));
        }
    }
    (StatusCode::OK, Json(json!({ "object": "list", "data": data }))).into_response()
}

pub async fn v1_chat_completions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> axum::response::Response {
    proxy_openai_endpoint(state, headers, payload, "chat/completions", false).await
}

pub async fn v1_embeddings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> axum::response::Response {
    proxy_openai_endpoint(state, headers, payload, "embeddings", true).await
}

async fn proxy_openai_endpoint(
    state: AppState,
    headers: HeaderMap,
    payload: Value,
    suffix: &str,
    for_embed: bool,
) -> axum::response::Response {
    let Some(user) = gateway_principal(&state, &headers).await else {
        return openai_err(
            StatusCode::UNAUTHORIZED,
            "Invalid Pluxa bearer token.",
            "unauthorized",
        );
    };

    let candidates = match load_candidates(&state, &user, for_embed).await {
        Ok(c) => c,
        Err(_) => {
            return openai_err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Failed to load AI provider pool.",
                "db_error",
            );
        }
    };
    if candidates.is_empty() {
        let kind = if for_embed { "embedding" } else { "chat" };
        return openai_err(
            StatusCode::SERVICE_UNAVAILABLE,
            &format!("No enabled {kind} AI provider accounts configured in Pluxa Core (Integrations -> Accounts -> AI Providers)."),
            "no_provider_configured",
        );
    }

    let requested_model = payload
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("");
    let ordered = order_candidates(candidates, requested_model, for_embed);

    match execute_failover_request(&ordered, suffix, &payload, for_embed).await {
        Ok((winner, body, failed_updates)) => {
            for (cid, st) in failed_updates {
                let _ = query("UPDATE ai_connections SET last_status = $1, updated_at = NOW() WHERE id = $2")
                    .bind(&st)
                    .bind(&cid)
                    .execute(state.db.pool())
                    .await;
            }
            let _ = query(
                "UPDATE ai_connections SET last_status = 'verified', checked_at = NOW(), updated_at = NOW() WHERE id = $1",
            )
            .bind(&winner.id)
            .execute(state.db.pool())
            .await;

            let mut resp = (StatusCode::OK, Json(body)).into_response();
            if let Ok(v) = HeaderValue::from_str(&winner.provider) {
                resp.headers_mut().insert("x-pluxa-provider", v);
            }
            if let Ok(v) = HeaderValue::from_str(&winner.label) {
                resp.headers_mut().insert("x-pluxa-account", v);
            }
            resp
        }
        Err((status, msg, failed_updates)) => {
            for (cid, st) in failed_updates {
                let _ = query("UPDATE ai_connections SET last_status = $1, updated_at = NOW() WHERE id = $2")
                    .bind(&st)
                    .bind(&cid)
                    .execute(state.db.pool())
                    .await;
            }
            openai_err(status, &msg, "upstream_failed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Router};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tokio::net::TcpListener;

    #[test]
    fn seal_and_unseal_bind_to_owner_and_connection() {
        let digest = Sha256::digest(b"test-master-secret");
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &digest).unwrap());
        let sealed = seal(&key, "user-1", "ai_123", "sk-or-v1-secret").unwrap();
        let plain = unseal(&key, "user-1", "ai_123", sealed.clone()).unwrap();
        assert_eq!(plain, "sk-or-v1-secret");
        assert!(unseal(&key, "user-2", "ai_123", sealed.clone()).is_err());
        assert!(unseal(&key, "user-1", "ai_999", sealed).is_err());
    }

    #[tokio::test]
    async fn failover_routes_chat_and_embeddings_past_rate_limited_account() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_chat = calls.clone();
        let calls_embed = calls.clone();

        let app = Router::new()
            .route(
                "/v1/chat/completions",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let c = calls_chat.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer key-1" {
                            return (
                                StatusCode::TOO_MANY_REQUESTS,
                                Json(json!({ "error": "rate limited" })),
                            );
                        }
                        (
                            StatusCode::OK,
                            Json(json!({
                                "choices": [{ "message": { "content": format!("ok:{}", body["model"].as_str().unwrap_or("")) } }],
                                "usage": { "total_tokens": 12 }
                            })),
                        )
                    }
                }),
            )
            .route(
                "/v1/embeddings",
                post(move |headers: HeaderMap, Json(body): Json<Value>| {
                    let c = calls_embed.clone();
                    async move {
                        c.fetch_add(1, Ordering::SeqCst);
                        let auth = headers
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("");
                        if auth == "Bearer key-1" {
                            return (
                                StatusCode::PAYMENT_REQUIRED,
                                Json(json!({ "error": "quota exhausted" })),
                            );
                        }
                        (
                            StatusCode::OK,
                            Json(json!({
                                "model": body["model"],
                                "data": [{ "embedding": [0.1, 0.2, 0.3] }]
                            })),
                        )
                    }
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let base = format!("http://{addr}/v1");
        let candidates = vec![
            Candidate {
                id: "ai_1".into(),
                label: "OpenRouter 1".into(),
                provider: "openrouter".into(),
                base_url: base.clone(),
                api_key: "key-1".into(),
                default_model: "openai/gpt-oss-120b".into(),
                embed_model: "gemini-embedding-001".into(),
                priority: 1,
            },
            Candidate {
                id: "ai_2".into(),
                label: "OpenRouter 2".into(),
                provider: "openrouter".into(),
                base_url: base,
                api_key: "key-2".into(),
                default_model: "openai/gpt-oss-120b".into(),
                embed_model: "gemini-embedding-001".into(),
                priority: 2,
            },
        ];

        let (winner, chat_res, chat_fails) = execute_failover_request(
            &candidates,
            "chat/completions",
            &json!({ "model": "auto", "messages": [{ "role": "user", "content": "hi" }] }),
            false,
        )
        .await
        .unwrap();
        assert_eq!(winner.label, "OpenRouter 2");
        assert_eq!(chat_fails, vec![("ai_1".to_string(), "rate_limited (429)".to_string())]);
        assert_eq!(
            chat_res["choices"][0]["message"]["content"].as_str(),
            Some("ok:openai/gpt-oss-120b")
        );

        let (embed_winner, embed_res, embed_fails) = execute_failover_request(
            &candidates,
            "embeddings",
            &json!({ "model": "auto", "input": ["hello"], "dimensions": 768 }),
            true,
        )
        .await
        .unwrap();
        assert_eq!(embed_winner.label, "OpenRouter 2");
        assert_eq!(embed_fails, vec![("ai_1".to_string(), "quota_exceeded (402)".to_string())]);
        assert_eq!(embed_res["model"].as_str(), Some("gemini-embedding-001"));
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }
}
