use crate::{
    auth::{self, AuthPrincipal},
    runs::Run,
    AppState,
};
use anyhow::{anyhow, ensure, Result};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rand_core::{OsRng, RngCore};
use reqwest::StatusCode as ReqStatus;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx_core::{query::query, row::Row};
use sqlx_postgres::PgRow;
use std::{sync::Arc, time::Duration};
use url::Url;
use uuid::Uuid;

type Response = (StatusCode, Json<Value>);
const ALLOWED_ACCELERATORS: &[&str] = &["cpu", "gpu", "tpu"];
const MAX_OUTPUT_FILES: usize = 50;
const KAGGLE_MCP_URL: &str = "https://www.kaggle.com/mcp";
const KAGGLE_API_URL: &str = "https://www.kaggle.com/api/v1/";
const MAX_PROVIDER_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub struct Service(Arc<ServiceInner>);

struct ServiceInner {
    key: LessSafeKey,
    client: KaggleClient,
    check_slots: tokio::sync::Semaphore,
}

impl Service {
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let Ok(storage_key) = std::env::var("PLUXA_KAGGLE_STORAGE_KEY") else {
            return Ok(None);
        };
        let raw_key = STANDARD
            .decode(storage_key)
            .map_err(|_| anyhow!("Invalid PLUXA_KAGGLE_STORAGE_KEY"))?;
        let key = LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &raw_key)
                .map_err(|_| anyhow::anyhow!("Invalid PLUXA_KAGGLE_STORAGE_KEY"))?,
        );
        let endpoint =
            std::env::var("PLUXA_KAGGLE_MCP_URL").unwrap_or_else(|_| KAGGLE_MCP_URL.to_string());
        let client = KaggleClient::new(&endpoint)?;
        Ok(Some(Self(Arc::new(ServiceInner {
            key,
            client,
            check_slots: tokio::sync::Semaphore::new(2),
        }))))
    }
}

fn associated_data(owner: &str, id: &str) -> String {
    format!("pluxa-kaggle-v1:{owner}:{id}")
}

fn seal(key: &LessSafeKey, owner: &str, id: &str, token: &str) -> anyhow::Result<Vec<u8>> {
    let mut nonce = [0u8; 12];
    OsRng.try_fill_bytes(&mut nonce)?;
    let mut bytes = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(associated_data(owner, id).as_bytes()),
        &mut bytes,
    )
    .map_err(|_| anyhow::anyhow!("Could not encrypt token"))?;
    Ok([nonce.as_slice(), bytes.as_slice()].concat())
}

fn unseal(key: &LessSafeKey, owner: &str, id: &str, mut bytes: Vec<u8>) -> anyhow::Result<String> {
    let (nonce, ciphertext) = bytes
        .split_at_mut_checked(12)
        .ok_or_else(|| anyhow::anyhow!("Invalid encrypted token"))?;
    let nonce = Nonce::try_assume_unique_for_key(nonce)
        .map_err(|_| anyhow::anyhow!("Invalid token nonce"))?;
    let token = key
        .open_in_place(
            nonce,
            Aad::from(associated_data(owner, id).as_bytes()),
            ciphertext,
        )
        .map_err(|_| anyhow::anyhow!("Could not decrypt token"))?;
    Ok(String::from_utf8(token.to_vec())?)
}

async fn owner(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let principal = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (principal.user_id != "system").then_some(principal.user_id)
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message })))
}

fn database_error() -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not access Kaggle connections.",
    )
}

fn disabled() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        "Kaggle connections are unavailable.",
    )
}

#[derive(Deserialize)]
pub struct ConnectionInput {
    #[serde(default)]
    label: String,
    #[serde(default)]
    notebook: String,
    token: Option<String>,
    #[serde(default)]
    verify: bool,
}

fn valid_token(token: &str) -> bool {
    (16..=512).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

fn valid_label(label: &str) -> bool {
    !label.is_empty() && label.len() <= 64 && !label.chars().any(char::is_control)
}

fn valid_notebook(value: &str) -> bool {
    let valid_part = |text: &str, limit| {
        !text.is_empty()
            && text.len() <= limit
            && text.as_bytes()[0].is_ascii_alphanumeric()
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    };
    value
        .split_once('/')
        .is_some_and(|(owner, slug)| valid_part(owner, 64) && valid_part(slug, 128))
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to see Kaggle connections.",
        );
    };
    let Ok(rows) = query(
        "SELECT id, label, notebook, kaggle_username, key_version, favorite_notebooks, checked_at
         FROM kaggle_connections WHERE user_id = $1 ORDER BY label",
    )
    .bind(user)
    .fetch_all(state.db.pool())
    .await
    else {
        return database_error();
    };
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.get::<String, _>("id"),
                "label": row.get::<String, _>("label"),
                "notebook": row.get::<String, _>("notebook"),
                "kaggle_username": row.try_get::<String, _>("kaggle_username").unwrap_or_default(),
                "key_version": row.try_get::<i32, _>("key_version").unwrap_or(1),
                "favorite_notebooks": row.try_get::<Value, _>("favorite_notebooks").unwrap_or_else(|_| json!([])),
                "checked_at": row.get::<Option<DateTime<Utc>>, _>("checked_at")
            })
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({"available": true, "connections": items})),
    )
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConnectionInput>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to add a Kaggle connection.",
        );
    };
    let raw_label = input.label.trim();
    let notebook = input.notebook.trim();
    let token = input.token.as_deref().unwrap_or_default().trim();
    if (!raw_label.is_empty() && !valid_label(raw_label))
        || (!notebook.is_empty() && !valid_notebook(notebook))
        || !valid_token(token)
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a Kaggle API token, and optionally a connection name or owner/slug notebook.",
        );
    }
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let verified_username = if input.verify {
        let Ok(creds) = KaggleCredentials::from_token(token) else {
            return error(StatusCode::BAD_REQUEST, "Provide a valid Kaggle API token (KGAT_...).");
        };
        match service.0.client.verify_identity(&creds).await {
            Ok(u) => Some(u),
            Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
        }
    } else {
        None
    };
    let key = &service.0.key;
    let id = Uuid::new_v4().to_string();
    let Ok(sealed) = seal(key, &user, &id, token) else {
        return database_error();
    };
    let Ok(mut tx) = state.db.pool().begin().await else {
        return database_error();
    };
    if query("SELECT pg_advisory_xact_lock(hashtextextended($1, 117429))")
        .bind(&user)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return database_error();
    }
    let label = if raw_label.is_empty() {
        let existing: Vec<String> = query("SELECT label FROM kaggle_connections WHERE user_id = $1")
            .bind(&user)
            .fetch_all(&mut *tx)
            .await
            .map(|rows| rows.into_iter().map(|r| r.get::<String, _>("label")).collect())
            .unwrap_or_default();
        let base = verified_username
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| notebook.split('/').next().filter(|s| !s.is_empty()))
            .unwrap_or("Kaggle");
        let candidate = base.chars().take(64).collect::<String>();
        if !existing.iter().any(|l| l == &candidate) {
            candidate
        } else {
            let mut chosen = candidate;
            for n in 2..=99 {
                let suffix = format!(" {n}");
                let max_base = 64usize.saturating_sub(suffix.len());
                let next = format!("{}{}", base.chars().take(max_base).collect::<String>(), suffix);
                if !existing.iter().any(|l| l == &next) {
                    chosen = next;
                    break;
                }
            }
            chosen
        }
    } else {
        raw_label.to_string()
    };
    let kaggle_username = verified_username.as_deref().unwrap_or("");
    let is_verified = verified_username.is_some();
    let result = query(
        "INSERT INTO kaggle_connections (id, user_id, label, notebook, sealed_token, kaggle_username, checked_at)
         SELECT $1, $2, $3, $4, $5, $6, CASE WHEN $7 THEN NOW() ELSE NULL END
         WHERE (SELECT COUNT(*) FROM kaggle_connections WHERE user_id = $2) < 16
         ON CONFLICT (user_id, label) DO NOTHING",
    )
    .bind(&id)
    .bind(&user)
    .bind(&label)
    .bind(notebook)
    .bind(sealed)
    .bind(kaggle_username)
    .bind(is_verified)
    .execute(&mut *tx)
    .await;
    match result {
        Ok(result) if result.rows_affected() == 0 => error(
            StatusCode::CONFLICT,
            "The name is in use or you reached the connection limit.",
        ),
        Ok(_) if tx.commit().await.is_ok() => (
            StatusCode::CREATED,
            Json(json!({
                "id": id,
                "label": label,
                "kaggle_username": verified_username,
            })),
        ),
        _ => database_error(),
    }
}

pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<ConnectionInput>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to edit a Kaggle connection.",
        );
    };
    let label = input.label.trim();
    let notebook = input.notebook.trim();
    let token = input.token.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if !valid_label(label)
        || (!notebook.is_empty() && !valid_notebook(notebook))
        || token.is_some_and(|token| !valid_token(token))
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a name, an optional owner/slug notebook, and a valid replacement token if needed.",
        );
    }
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let verified_username = if input.verify {
        if let Some(tok) = token {
            let Ok(creds) = KaggleCredentials::from_token(tok) else {
                return error(StatusCode::BAD_REQUEST, "Provide a valid Kaggle API token (KGAT_...).");
            };
            match service.0.client.verify_identity(&creds).await {
                Ok(u) => Some(u),
                Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
            }
        } else {
            None
        }
    } else {
        None
    };
    let key = &service.0.key;
    let sealed = match token.map(|token| seal(key, &user, &id, token)).transpose() {
        Ok(sealed) => sealed,
        Err(_) => return database_error(),
    };
    match query(
        "UPDATE kaggle_connections
         SET label = $3, notebook = $4, sealed_token = COALESCE($5, sealed_token),
             checked_at = CASE
                 WHEN $6::text IS NOT NULL THEN NOW()
                 WHEN notebook <> $4 OR $5 IS NOT NULL THEN NULL
                 ELSE checked_at
             END,
             kaggle_username = CASE
                 WHEN $6::text IS NOT NULL THEN $6
                 WHEN $5 IS NOT NULL THEN ''
                 ELSE kaggle_username
             END,
             updated_at = NOW()
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .bind(label)
    .bind(notebook)
    .bind(sealed)
    .bind(&verified_username)
    .execute(state.db.pool())
    .await
    {
        Ok(result) if result.rows_affected() == 1 => (
            StatusCode::OK,
            Json(json!({"ok": true, "kaggle_username": verified_username})),
        ),
        Ok(_) => error(StatusCode::NOT_FOUND, "Connection not found."),
        Err(sqlx_core::error::Error::Database(err)) if err.is_unique_violation() => error(
            StatusCode::CONFLICT,
            "This connection name is already in use.",
        ),
        Err(_) => database_error(),
    }
}

pub async fn disconnect(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to disconnect a Kaggle account.",
        );
    };
    match query("DELETE FROM kaggle_connections WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user)
        .execute(state.db.pool())
        .await
    {
        Ok(result) if result.rows_affected() == 1 => (StatusCode::OK, Json(json!({"ok": true}))),
        Ok(_) => error(StatusCode::NOT_FOUND, "Connection not found."),
        Err(_) => database_error(),
    }
}

pub async fn check(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to test a Kaggle connection.",
        );
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let Ok(record) = query(
        "SELECT notebook, sealed_token FROM kaggle_connections WHERE id = $1 AND user_id = $2",
    )
    .bind(&id)
    .bind(&user)
    .fetch_optional(state.db.pool())
    .await
    else {
        return database_error();
    };
    let Some(row) = record else {
        return error(StatusCode::NOT_FOUND, "Connection not found.");
    };
    if !state.kaggle_limit.allow(&user, 6, 60).await {
        return error(StatusCode::TOO_MANY_REQUESTS, "Wait before testing again.");
    }
    let Ok(_slot) = service.0.check_slots.try_acquire() else {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Connection tests are busy. Try again shortly.",
        );
    };
    let sealed: Vec<u8> = row.get("sealed_token");
    let Ok(token) = unseal(&service.0.key, &user, &id, sealed.clone()) else {
        return database_error();
    };
    let notebook: String = row.get("notebook");
    let creds = match KaggleCredentials::from_token(&token) {
        Ok(creds) => creds,
        Err(err) => return error(StatusCode::UNPROCESSABLE_ENTITY, &err.to_string()),
    };
    if let Err(err) = service
        .0
        .client
        .notebook_status(&creds, &notebook, None)
        .await
    {
        return error(StatusCode::UNPROCESSABLE_ENTITY, &err.to_string());
    }
    match query("UPDATE kaggle_connections SET checked_at = NOW() WHERE id = $1 AND user_id = $2 AND notebook = $3 AND sealed_token = $4")
        .bind(id)
        .bind(user)
        .bind(notebook)
        .bind(sealed)
        .execute(state.db.pool())
        .await
    {
        Ok(result) if result.rows_affected() == 1 => (StatusCode::OK, Json(json!({"ok": true}))),
        Ok(_) => error(StatusCode::CONFLICT, "The connection changed during the test. Test it again."),
        Err(_) => database_error(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KaggleCredentials {
    pub username: String,
    pub key: String,
}

impl KaggleCredentials {
    fn from_token(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.starts_with('{') {
            let parsed: KaggleCredentials = serde_json::from_str(trimmed)
                .map_err(|_| anyhow!("Invalid kaggle.json token format."))?;
            ensure!(
                !parsed.username.trim().is_empty() && !parsed.key.trim().is_empty(),
                "kaggle.json must contain username and key."
            );
            return Ok(Self {
                username: parsed.username.trim().to_string(),
                key: parsed.key.trim().to_string(),
            });
        }
        if let Some((u, k)) = trimmed.split_once(':') {
            if !u.trim().is_empty() && !k.trim().is_empty() && !trimmed.starts_with("KGAT_") {
                return Ok(Self {
                    username: u.trim().to_string(),
                    key: k.trim().to_string(),
                });
            }
        }
        ensure!(!trimmed.is_empty(), "Missing Kaggle token.");
        Ok(Self {
            username: String::new(),
            key: trimmed.to_string(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotebookSummary {
    pub reference: String,
    pub title: String,
    pub author: String,
    pub last_run_time: Option<String>,
    pub is_private: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KaggleApproval {
    pub id: String,
    pub connection_id: String,
    pub action: String,
    pub target: String,
    pub source_repo: String,
    pub source_path: String,
    pub revision: String,
    pub accelerator: String,
    pub dataset_sources: Option<Value>,
    pub expires_at: DateTime<Utc>,
    pub consumed_at: Option<DateTime<Utc>>,
}

impl KaggleApproval {
    fn from_row(row: PgRow) -> Self {
        Self {
            id: row.get("id"),
            connection_id: row.get("connection_id"),
            action: row.get("action"),
            target: row.get("target"),
            source_repo: row.get("source_repo"),
            source_path: row.get("source_path"),
            revision: row.get("revision"),
            accelerator: row.get("accelerator"),
            dataset_sources: row.try_get("dataset_sources").ok().flatten(),
            expires_at: row.get("expires_at"),
            consumed_at: row.get("consumed_at"),
        }
    }
}

fn valid_accelerator(accel: &str) -> bool {
    ALLOWED_ACCELERATORS.contains(&accel)
}

fn valid_revision(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KaggleSubmitOutcome {
    Accepted { external_id: String, url: String },
    Ambiguous,
    Throttled,
    Rejected(String),
}

pub struct KaggleClient {
    endpoint: Url,
    api_endpoint: Url,
    http: reqwest::Client,
}

#[derive(Debug)]
enum McpError {
    LegacyCredential,
    Unauthorized,
    NotFound,
    Throttled,
    Rejected(String),
    Transport,
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LegacyCredential => {
                f.write_str("Generate a Kaggle API token (KGAT) for MCP access.")
            }
            Self::Unauthorized => {
                f.write_str("Kaggle rejected the token or denied access to this resource.")
            }
            Self::NotFound => f.write_str("The requested Kaggle resource was not found."),
            Self::Throttled => f.write_str("Kaggle is rate limiting requests."),
            Self::Rejected(detail) if !detail.is_empty() => {
                write!(f, "Kaggle MCP rejected this operation: {detail}")
            }
            Self::Rejected(_) => f.write_str("Kaggle MCP rejected this operation."),
            Self::Transport => {
                f.write_str("Kaggle MCP is unavailable or returned an unexpected response.")
            }
        }
    }
}

impl std::error::Error for McpError {}

impl KaggleClient {
    fn new(endpoint: &str) -> Result<Self> {
        let url = Url::parse(endpoint)?;
        let loopback = url.host_str().is_some_and(|host| host == "127.0.0.1");
        ensure!(
            endpoint == KAGGLE_MCP_URL
                || (loopback
                    && url.scheme() == "http"
                    && url.path() == "/mcp"
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()),
            "Invalid Kaggle MCP endpoint."
        );
        let mut api_endpoint = url.clone();
        if endpoint == KAGGLE_MCP_URL {
            api_endpoint = Url::parse(KAGGLE_API_URL)?;
        } else {
            api_endpoint.set_path("/api/v1/");
            api_endpoint.set_query(None);
            api_endpoint.set_fragment(None);
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .user_agent("Pluxa-Hub/0.2")
            .build()?;
        Ok(Self {
            endpoint: url,
            api_endpoint,
            http,
        })
    }

    async fn call(
        &self,
        creds: &KaggleCredentials,
        name: &str,
        args: Value,
    ) -> Result<Value, McpError> {
        if !creds.key.starts_with("KGAT_") {
            return Err(McpError::LegacyCredential);
        }
        let id = Uuid::new_v4().to_string();
        let response = self
            .http
            .post(self.endpoint.clone())
            .bearer_auth(&creds.key)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", crate::ext::PROTOCOL_VERSION)
            .json(&json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": name, "arguments": {"request": args}}
            }))
            .send()
            .await
            .map_err(|_| McpError::Transport)?;
        match response.status() {
            ReqStatus::UNAUTHORIZED | ReqStatus::FORBIDDEN => return Err(McpError::Unauthorized),
            ReqStatus::TOO_MANY_REQUESTS => return Err(McpError::Throttled),
            status if !status.is_success() => return Err(McpError::Transport),
            _ => {}
        }
        let bytes = read_limited(response)
            .await
            .map_err(|_| McpError::Transport)?;
        let decoded = decode_mcp_result(&bytes, &id);
        if let Err(ref err) = decoded {
            tracing::warn!(tool = name, error = %err, "Kaggle MCP tool call failed");
        }
        decoded
    }

    async fn save_kernel_rest(
        &self,
        creds: &KaggleCredentials,
        request: &Value,
        execution_type: &str,
    ) -> Result<Value, McpError> {
        if !creds.key.starts_with("KGAT_") {
            return Err(McpError::LegacyCredential);
        }
        let url = self
            .api_endpoint
            .join("kernels/push")
            .map_err(|_| McpError::Transport)?;
        let mut body = request.clone();
        body["kernelExecutionType"] = json!(execution_type);
        let response = self
            .http
            .post(url)
            .bearer_auth(&creds.key)
            .header("accept", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|_| McpError::Transport)?;
        let status = response.status();
        let bytes = read_limited(response)
            .await
            .map_err(|_| McpError::Transport)?;
        let parsed = serde_json::from_slice::<Value>(&bytes).ok();
        match status {
            ReqStatus::UNAUTHORIZED | ReqStatus::FORBIDDEN => Err(McpError::Unauthorized),
            ReqStatus::TOO_MANY_REQUESTS => Err(McpError::Throttled),
            status if !status.is_success() => {
                if status.is_server_error() {
                    return Err(McpError::Transport);
                }
                let detail = parsed
                    .as_ref()
                    .and_then(|body| {
                        invalid_sources_message(body).or_else(|| {
                            body.get("error")
                                .or_else(|| body.get("message"))
                                .or_else(|| body.get("detail"))
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|msg| !msg.is_empty())
                                .map(|msg| msg.chars().take(300).collect::<String>())
                        })
                    })
                    .unwrap_or_else(|| format!("Kaggle REST returned HTTP {status}"));
                Err(McpError::Rejected(detail))
            }
            _ => parsed.ok_or(McpError::Transport),
        }
    }

    async fn save_kernel_with_datasets(
        &self,
        creds: &KaggleCredentials,
        target: &str,
        request: &Value,
        datasets: Option<&[String]>,
    ) -> KaggleSubmitOutcome {
        let mut request = request.clone();
        if datasets.map_or(false, |list| !list.is_empty()) {
            match self.save_kernel_rest(creds, &request, "QUICK_SAVE").await {
                Ok(body) => {
                    if let Some(msg) = save_kernel_error(&body) {
                        return KaggleSubmitOutcome::Rejected(msg);
                    }
                    if let Some(id) = save_kernel_id(&body) {
                        request["id"] = json!(id);
                    }
                }
                Err(err) => return save_kernel_error_outcome(err, target),
            }
        }
        match self
            .save_kernel_rest(creds, &request, "SAVE_AND_RUN_ALL")
            .await
        {
            Ok(body) => save_kernel_outcome(body, target),
            Err(err) => save_kernel_error_outcome(err, target),
        }
    }

    pub async fn verify_identity(&self, creds: &KaggleCredentials) -> Result<String> {
        let notebooks = self.list_owned_notebooks(creds, 1, 1, "").await?;
        let notebook = notebooks.first().ok_or_else(|| {
            anyhow!("Kaggle MCP did not return an owned notebook to verify your username.")
        })?;
        let (username, _) = notebook
            .reference
            .split_once('/')
            .ok_or_else(|| anyhow!("Kaggle returned an invalid notebook reference."))?;
        Ok(username.to_string())
    }

    pub async fn list_owned_notebooks(
        &self,
        creds: &KaggleCredentials,
        page: u32,
        page_size: u32,
        search: &str,
    ) -> Result<Vec<NotebookSummary>> {
        self.list_notebooks_with_group(creds, "Profile", page, page_size, search)
            .await
    }

    pub async fn list_notebooks_with_group(
        &self,
        creds: &KaggleCredentials,
        group: &str,
        page: u32,
        page_size: u32,
        search: &str,
    ) -> Result<Vec<NotebookSummary>> {
        let mut args =
            json!({"group": group, "page": page.max(1), "pageSize": page_size.clamp(1, 50)});
        if !search.trim().is_empty() {
            args["search"] = json!(search.trim());
        }
        let body = self.call(creds, "search_notebooks", args).await?;
        let list = body.get("kernels").and_then(Value::as_array);
        if list.is_none()
            && body
                .as_object()
                .is_none_or(|object| object.keys().any(|key| key != "next_page_token"))
        {
            return Err(McpError::Transport.into());
        }
        Ok(list
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let reference = item.get("ref")?.as_str()?.to_string();
                if !valid_notebook(&reference) {
                    return None;
                }
                Some(NotebookSummary {
                    title: item
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or(&reference)
                        .to_string(),
                    author: item
                        .get("author")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    last_run_time: item
                        .get("last_run_time")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    is_private: item.get("is_private").and_then(Value::as_bool),
                    reference,
                })
            })
            .collect())
    }

    async fn notebook_status(
        &self,
        creds: &KaggleCredentials,
        reference: &str,
        version: Option<&str>,
    ) -> Result<Value> {
        Ok(self
            .call(
                creds,
                "get_notebook_session_status",
                notebook_args(reference, version)?,
            )
            .await?)
    }

    async fn inspect_notebook_version(
        &self,
        creds: &KaggleCredentials,
        reference: &str,
        version: Option<&str>,
    ) -> Result<Value> {
        let status = self.notebook_status(creds, reference, version).await?;
        let mut args = notebook_args(reference, version)?;
        args["pageSize"] = json!(MAX_OUTPUT_FILES);
        let files = self
            .call(creds, "list_notebook_session_output", args)
            .await
            .ok()
            .map(|body| parse_session_output(&body).0);
        Ok(json!({
            "reference": reference,
            "url": format!("https://www.kaggle.com/code/{reference}"),
            "status": status.get("status").and_then(Value::as_str).unwrap_or("unknown"),
            "failure_message": status.get("failure_message").and_then(Value::as_str).map(|message| message.chars().take(512).collect::<String>()),
            "files": files,
        }))
    }

    pub async fn inspect_notebook(
        &self,
        creds: &KaggleCredentials,
        reference: &str,
    ) -> Result<Value> {
        self.inspect_notebook_version(creds, reference, None).await
    }

    pub async fn read_notebook_detail(
        &self,
        creds: &KaggleCredentials,
        reference: &str,
    ) -> Result<Value> {
        let Some((owner, slug)) = reference.split_once('/') else {
            anyhow::bail!("Use owner/slug for the Kaggle notebook reference.");
        };
        if !valid_notebook(reference) {
            anyhow::bail!("Invalid Kaggle notebook reference.");
        }
        let info = self
            .call(
                creds,
                "get_notebook_info",
                json!({"userName": owner, "kernelSlug": slug}),
            )
            .await
            .ok();
        let status = self.notebook_status(creds, reference, None).await.ok();
        let mut out_args = notebook_args(reference, None)?;
        out_args["pageSize"] = json!(MAX_OUTPUT_FILES);
        let (files, log) = self
            .call(creds, "list_notebook_session_output", out_args)
            .await
            .ok()
            .map(|body| parse_session_output(&body))
            .unwrap_or_else(|| (Vec::new(), String::new()));

        if info.is_none() && status.is_none() {
            anyhow::bail!("Could not load notebook details from Kaggle.");
        }

        let meta = info.as_ref().and_then(|b| b.get("metadata"));
        let source = info
            .as_ref()
            .and_then(|b| {
                b.get("blob")
                    .and_then(|blob| blob.get("source"))
                    .and_then(Value::as_str)
                    .or_else(|| b.get("source").and_then(Value::as_str))
                    .or_else(|| b.get("code").and_then(Value::as_str))
            })
            .unwrap_or("");
        let title = meta
            .and_then(|m| m.get("title"))
            .and_then(Value::as_str)
            .unwrap_or(slug);
        let enable_gpu = meta
            .and_then(|m| m.get("enable_gpu").or_else(|| m.get("enableGpu")))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let enable_tpu = meta
            .and_then(|m| m.get("enable_tpu").or_else(|| m.get("enableTpu")))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let enable_internet = meta
            .and_then(|m| m.get("enable_internet").or_else(|| m.get("enableInternet")))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let is_private = meta
            .and_then(|m| m.get("is_private").or_else(|| m.get("isPrivate")))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let language = meta
            .and_then(|m| m.get("language"))
            .and_then(Value::as_str)
            .unwrap_or("python");
        let kernel_type = meta
            .and_then(|m| m.get("kernel_type").or_else(|| m.get("kernelType")))
            .and_then(Value::as_str)
            .unwrap_or("notebook");
        let accelerator = if enable_tpu {
            "tpu"
        } else if enable_gpu {
            "gpu"
        } else {
            "cpu"
        };

        let dataset_data_sources: Vec<String> = meta
            .and_then(|m| {
                m.get("dataset_data_sources")
                    .or_else(|| m.get("datasetDataSources"))
                    .and_then(Value::as_array)
            })
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        Ok(json!({
            "reference": reference,
            "title": title,
            "url": format!("https://www.kaggle.com/code/{reference}"),
            "status": status.as_ref().and_then(|s| s.get("status")).and_then(Value::as_str).unwrap_or("unknown"),
            "failure_message": status.as_ref().and_then(|s| s.get("failure_message")).and_then(Value::as_str).map(|m| m.chars().take(512).collect::<String>()),
            "language": language,
            "kernel_type": kernel_type,
            "is_private": is_private,
            "accelerator": accelerator,
            "enable_internet": enable_internet,
            "dataset_data_sources": dataset_data_sources,
            "source": source,
            "files": files,
            "log": log,
        }))
    }

    pub async fn read_notebook_session_status(
        &self,
        creds: &KaggleCredentials,
        reference: &str,
    ) -> Result<Value> {
        if !valid_notebook(reference) {
            anyhow::bail!("Invalid Kaggle notebook reference.");
        }
        let status = self.notebook_status(creds, reference, None).await?;
        let mut out_args = notebook_args(reference, None)?;
        out_args["pageSize"] = json!(MAX_OUTPUT_FILES);
        let (files, log) = self
            .call(creds, "list_notebook_session_output", out_args)
            .await
            .ok()
            .map(|body| parse_session_output(&body))
            .unwrap_or_else(|| (Vec::new(), String::new()));
        Ok(json!({
            "reference": reference,
            "url": format!("https://www.kaggle.com/code/{reference}"),
            "status": status.get("status").and_then(Value::as_str).unwrap_or("unknown"),
            "failure_message": status
                .get("failure_message")
                .and_then(Value::as_str)
                .map(|m| m.chars().take(512).collect::<String>()),
            "files": files,
            "log": log,
        }))
    }

    async fn search_datasets(
        &self,
        creds: &KaggleCredentials,
        group: &str,
        search: &str,
        page: u32,
    ) -> Result<Vec<Value>> {
        let mut args = json!({"group": group, "page": page.max(1), "pageSize": 20});
        if !search.trim().is_empty() {
            args["search"] = json!(search.trim());
        }
        let body = self.call(creds, "search_datasets", args).await?;
        let results = body.get("datasets").and_then(Value::as_array);
        if results.is_none()
            && body
                .as_object()
                .is_none_or(|object| object.keys().any(|key| key != "next_page_token"))
        {
            return Err(McpError::Transport.into());
        }
        Ok(results
            .into_iter()
            .flatten()
            .take(20)
            .filter_map(|dataset| {
                let raw_ref = dataset.get("ref").and_then(Value::as_str)?;
                let reference = raw_ref.trim().to_lowercase();
                if !valid_notebook(&reference) {
                    return None;
                }
                let slug = reference.split_once('/').map(|(_, s)| s).unwrap_or(&reference);
                Some(json!({
                    "reference": reference,
                    "title": dataset.get("title").and_then(Value::as_str).unwrap_or(&reference),
                    "subtitle": dataset.get("subtitle").and_then(Value::as_str).unwrap_or(""),
                    "owner": dataset.get("owner_ref").or_else(|| dataset.get("owner_name")).and_then(Value::as_str).unwrap_or(""),
                    "is_private": dataset.get("is_private").or_else(|| dataset.get("isPrivate")).and_then(Value::as_bool),
                    "total_bytes": dataset.get("total_bytes").or_else(|| dataset.get("totalBytes")).and_then(json_i64),
                    "version": dataset.get("current_version_number").or_else(|| dataset.get("currentVersionNumber")).and_then(json_u64),
                    "last_updated": dataset.get("last_updated").or_else(|| dataset.get("lastUpdated")).and_then(Value::as_str),
                    "input_path": format!("/kaggle/input/{slug}"),
                    "url": format!("https://www.kaggle.com/datasets/{reference}"),
                }))
            })
            .collect())
    }

    pub async fn read_dataset_detail(
        &self,
        creds: &KaggleCredentials,
        reference: &str,
    ) -> Result<Value> {
        let Some((owner, slug)) = reference.split_once('/') else {
            anyhow::bail!("Use owner/slug for the Kaggle dataset reference.");
        };
        if !valid_notebook(reference) {
            anyhow::bail!("Invalid Kaggle dataset reference.");
        }
        let info = self
            .call(
                creds,
                "get_dataset_info",
                json!({"ownerSlug": owner, "datasetSlug": slug}),
            )
            .await
            .ok();
        let files_resp = self
            .call(
                creds,
                "list_dataset_files",
                json!({"ownerSlug": owner, "datasetSlug": slug, "pageSize": 50}),
            )
            .await
            .ok();

        if info.is_none() && files_resp.is_none() {
            anyhow::bail!("Could not load dataset details from Kaggle.");
        }

        let files: Vec<Value> = files_resp
            .as_ref()
            .and_then(|b| {
                b.get("dataset_files")
                    .or_else(|| b.get("datasetFiles"))
                    .and_then(Value::as_array)
            })
            .or_else(|| info.as_ref().and_then(|b| b.get("files").and_then(Value::as_array)))
            .map(|arr| {
                arr.iter()
                    .take(50)
                    .filter_map(|f| {
                        let name = f.get("name").or_else(|| f.get("ref")).and_then(Value::as_str)?;
                        Some(json!({
                            "name": name,
                            "total_bytes": f.get("total_bytes").or_else(|| f.get("totalBytes")).and_then(json_i64),
                            "file_type": f.get("file_type").or_else(|| f.get("fileType")).and_then(Value::as_str).unwrap_or(""),
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(json!({
            "reference": reference,
            "title": info.as_ref().and_then(|b| b.get("title")).and_then(Value::as_str).unwrap_or(slug),
            "subtitle": info.as_ref().and_then(|b| b.get("subtitle")).and_then(Value::as_str).unwrap_or(""),
            "owner": info.as_ref().and_then(|b| b.get("owner_ref").or_else(|| b.get("owner_name"))).and_then(Value::as_str).unwrap_or(owner),
            "is_private": info.as_ref().and_then(|b| b.get("is_private").or_else(|| b.get("isPrivate"))).and_then(Value::as_bool),
            "total_bytes": info.as_ref().and_then(|b| b.get("total_bytes").or_else(|| b.get("totalBytes"))).and_then(json_i64),
            "version": info.as_ref().and_then(|b| b.get("current_version_number").or_else(|| b.get("currentVersionNumber"))).and_then(json_u64),
            "input_path": format!("/kaggle/input/{slug}"),
            "url": format!("https://www.kaggle.com/datasets/{reference}"),
            "files": files,
        }))
    }

    /// Verifies that every dataset is readable with these credentials so a
    /// missing share fails early with an actionable message.
    pub async fn check_datasets(
        &self,
        creds: &KaggleCredentials,
        username: &str,
        datasets: &[String],
    ) -> Result<(), String> {
        for reference in datasets {
            let Some((owner, slug)) = reference.split_once('/') else {
                return Err(format!("Dataset \"{reference}\" must use owner/slug."));
            };
            match self
                .call(
                    creds,
                    "get_dataset_info",
                    json!({"ownerSlug": owner, "datasetSlug": slug}),
                )
                .await
            {
                Err(McpError::Unauthorized) => {
                    let account = if username.is_empty() {
                        "this Kaggle account".to_string()
                    } else {
                        format!("Kaggle account @{username}")
                    };
                    return Err(format!(
                        "Dataset {reference} is not accessible to {account}. Share it with that account (dataset Settings → Sharing) or make it public."
                    ));
                }
                Err(McpError::NotFound) => {
                    return Err(format!(
                        "Dataset {reference} was not found. Check the owner/slug, and share it with this account if it is private."
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    async fn push_notebook(
        &self,
        creds: &KaggleCredentials,
        target: &str,
        action: &str,
        accelerator: &str,
        datasets: Option<&[String]>,
        source: String,
    ) -> KaggleSubmitOutcome {
        let (owner, slug) = target
            .split_once('/')
            .expect("validated notebook reference");
        let mut request = json!({
            "slug": target, "text": source, "language": "python", "kernelType": "notebook",
            "isPrivate": true, "enableGpu": accelerator == "gpu",
            "enableTpu": accelerator == "tpu", "enableInternet": true
        });
        let existing = self
            .call(
                creds,
                "get_notebook_info",
                json!({"userName":owner,"kernelSlug":slug}),
            )
            .await;
        match (action, existing) {
            // Kaggle sometimes reports Unauthorized instead of NotFound for a slug
            // that does not exist yet. For create, `save_notebook` is the real
            // permission gate, so both responses mean "no existing notebook".
            ("create", Err(McpError::NotFound | McpError::Unauthorized)) => {
                request["newTitle"] = json!(slug);
            }
            ("push", Ok(body)) => {
                let Some(metadata) = body.get("metadata") else {
                    return KaggleSubmitOutcome::Rejected(
                        "Kaggle did not return the existing notebook metadata.".into(),
                    );
                };
                if metadata["ref"] != target
                    || metadata["kernel_type"] != "notebook"
                    || metadata["language"] != "python"
                {
                    return KaggleSubmitOutcome::Rejected(
                        "Only Python notebooks owned by this account can be updated from GitHub runs."
                            .into(),
                    );
                }
                let Some(id) = metadata["id"].as_u64().filter(|v| *v > 0) else {
                    return KaggleSubmitOutcome::Rejected(
                        "Kaggle did not return a notebook ID.".into(),
                    );
                };
                request["id"] = json!(id);
                if let Some(is_priv) = metadata
                    .get("is_private")
                    .or_else(|| metadata.get("isPrivate"))
                    .and_then(Value::as_bool)
                {
                    request["isPrivate"] = json!(is_priv);
                }
                if let Some(enable_net) = metadata
                    .get("enable_internet")
                    .or_else(|| metadata.get("enableInternet"))
                    .and_then(Value::as_bool)
                {
                    request["enableInternet"] = json!(enable_net);
                }
                for (from, to) in [
                    ("title", "newTitle"),
                    ("dataset_data_sources", "datasetDataSources"),
                    ("competition_data_sources", "competitionDataSources"),
                    ("kernel_data_sources", "kernelDataSources"),
                    ("model_data_sources", "modelDataSources"),
                    ("category_ids", "categoryIds"),
                ] {
                    if let Some(value) = metadata.get(from) {
                        request[to] = value.clone();
                    }
                }
            }
            ("create", Ok(_)) => {
                return KaggleSubmitOutcome::Rejected(
                    "This Kaggle notebook already exists. Choose a new name.".into(),
                )
            }
            (_, Err(McpError::Unauthorized)) => {
                return KaggleSubmitOutcome::Rejected(format!(
                    "Kaggle denied access while reading notebook {target} (get_notebook_info). Check that this connection's token is valid and owns the notebook."
                ))
            }
            (_, Err(err)) => return KaggleSubmitOutcome::Rejected(err.to_string()),
            _ => return KaggleSubmitOutcome::Rejected("Unsupported notebook action.".into()),
        }
        if let Some(list) = datasets {
            request["datasetDataSources"] = json!(list);
        }
        self.save_kernel_with_datasets(creds, target, &request, datasets)
            .await
    }

    async fn save_notebook_source(
        &self,
        creds: &KaggleCredentials,
        target: &str,
        action: &str,
        title: &str,
        accelerator: &str,
        enable_internet: bool,
        dataset_data_sources: Option<&[String]>,
        source: &str,
    ) -> KaggleSubmitOutcome {
        let Some((owner, slug)) = target.split_once('/') else {
            return KaggleSubmitOutcome::Rejected("Use owner/slug for the target notebook.".into());
        };
        let mut kernel_type = "notebook".to_string();
        let mut language = "python".to_string();
        let mut request = json!({
            "slug": target,
            "language": language,
            "kernelType": kernel_type,
            "isPrivate": true,
            "enableGpu": accelerator == "gpu",
            "enableTpu": accelerator == "tpu",
            "enableInternet": enable_internet
        });
        let existing = self
            .call(
                creds,
                "get_notebook_info",
                json!({"userName": owner, "kernelSlug": slug}),
            )
            .await;
        match (action, existing) {
            // See push_notebook: Kaggle may answer Unauthorized for an absent
            // slug. Treat it as absent here too and let save_notebook decide.
            ("create", Err(McpError::NotFound | McpError::Unauthorized)) => {
                let clean_title = title.trim();
                request["newTitle"] = json!(if clean_title.is_empty() { slug } else { clean_title });
            }
            ("push", Ok(body)) => {
                let Some(metadata) = body.get("metadata") else {
                    return KaggleSubmitOutcome::Rejected(
                        "Kaggle did not return the existing notebook metadata.".into(),
                    );
                };
                let Some(id) = metadata["id"].as_u64().filter(|v| *v > 0) else {
                    return KaggleSubmitOutcome::Rejected(
                        "Kaggle did not return a notebook ID.".into(),
                    );
                };
                request["id"] = json!(id);
                if let Some(kt) = metadata
                    .get("kernel_type")
                    .or_else(|| metadata.get("kernelType"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    kernel_type = kt.to_lowercase();
                    request["kernelType"] = json!(kernel_type);
                }
                if let Some(lang) = metadata
                    .get("language")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    language = lang.to_lowercase();
                    request["language"] = json!(language);
                }
                if let Some(is_priv) = metadata
                    .get("is_private")
                    .or_else(|| metadata.get("isPrivate"))
                    .and_then(Value::as_bool)
                {
                    request["isPrivate"] = json!(is_priv);
                }
                let clean_title = title.trim();
                if !clean_title.is_empty() {
                    request["newTitle"] = json!(clean_title);
                } else if let Some(old_title) = metadata.get("title") {
                    request["newTitle"] = old_title.clone();
                }
                for (from, to) in [
                    ("dataset_data_sources", "datasetDataSources"),
                    ("competition_data_sources", "competitionDataSources"),
                    ("kernel_data_sources", "kernelDataSources"),
                    ("model_data_sources", "modelDataSources"),
                    ("category_ids", "categoryIds"),
                ] {
                    if let Some(value) = metadata.get(from) {
                        request[to] = value.clone();
                    }
                }
            }
            ("create", Ok(_)) => {
                return KaggleSubmitOutcome::Rejected(
                    "This Kaggle notebook already exists. Choose a new slug or edit the existing one.".into(),
                );
            }
            (_, Err(err)) => return KaggleSubmitOutcome::Rejected(err.to_string()),
            _ => return KaggleSubmitOutcome::Rejected("Unsupported notebook action.".into()),
        }
        request["text"] = if kernel_type == "script" {
            json!(source)
        } else {
            json!(ensure_ipynb_json(source))
        };
        if let Some(datasets) = dataset_data_sources {
            request["datasetDataSources"] = json!(datasets);
        }
        self.save_kernel_with_datasets(creds, target, &request, dataset_data_sources)
            .await
    }
}

fn invalid_sources_message(body: &Value) -> Option<String> {
    let mut messages = Vec::new();
    for (field, label) in [
        ("invalidDatasetSources", "dataset"),
        ("invalid_dataset_sources", "dataset"),
        ("invalidCompetitionSources", "competition"),
        ("invalid_competition_sources", "competition"),
        ("invalidKernelSources", "kernel"),
        ("invalid_kernel_sources", "kernel"),
        ("invalidModelSources", "model"),
        ("invalid_model_sources", "model"),
    ] {
        if let Some(values) = body.get(field).and_then(Value::as_array) {
            if !values.is_empty() {
                let joined = values
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                let listed = if joined.is_empty() {
                    "invalid".to_string()
                } else {
                    joined
                };
                messages.push(format!("{label}: {listed}"));
            }
        }
    }
    (!messages.is_empty())
        .then(|| format!("Kaggle rejected these sources: {}", messages.join("; ")))
}

fn save_kernel_error(body: &Value) -> Option<String> {
    if let Some(msg) = invalid_sources_message(body) {
        return Some(msg);
    }
    body.get("error")
        .or_else(|| body.get("message"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|msg| !msg.is_empty())
        .map(|msg| msg.chars().take(300).collect::<String>())
}

fn save_kernel_id(body: &Value) -> Option<u64> {
    body.get("kernelId")
        .or_else(|| body.get("kernel_id"))
        .and_then(json_u64)
        .filter(|id| *id > 0)
}

fn save_kernel_outcome(body: Value, target: &str) -> KaggleSubmitOutcome {
    if let Some(msg) = save_kernel_error(&body) {
        return KaggleSubmitOutcome::Rejected(msg);
    }
    let version = body
        .get("versionNumber")
        .or_else(|| body.get("version_number"))
        .or_else(|| body.get("version"))
        .and_then(json_u64)
        .filter(|value| *value > 0);
    match version {
        Some(version) => KaggleSubmitOutcome::Accepted {
            external_id: format!("v{version}"),
            url: format!("https://www.kaggle.com/code/{target}?scriptVersionId={version}"),
        },
        None => KaggleSubmitOutcome::Ambiguous,
    }
}

fn save_kernel_error_outcome(err: McpError, target: &str) -> KaggleSubmitOutcome {
    match err {
        McpError::Unauthorized => KaggleSubmitOutcome::Rejected(format!(
            "Kaggle denied saving notebook {target} (kernels/push). Check that the token owns the notebook, attached datasets are shared with this account, and GPU/internet settings are enabled for the account."
        )),
        McpError::LegacyCredential => KaggleSubmitOutcome::Rejected(
            "Generate a Kaggle API token (KGAT) for REST publishing.".into(),
        ),
        McpError::NotFound => KaggleSubmitOutcome::Rejected(format!(
            "Kaggle could not find notebook {target} while saving."
        )),
        McpError::Throttled => KaggleSubmitOutcome::Throttled,
        McpError::Rejected(msg) if !msg.is_empty() => KaggleSubmitOutcome::Rejected(msg),
        _ => KaggleSubmitOutcome::Ambiguous,
    }
}

fn json_i64(val: &Value) -> Option<i64> {
    val.as_i64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
}

fn json_u64(val: &Value) -> Option<u64> {
    val.as_u64()
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

const MAX_SESSION_LOG_CHARS: usize = 65_536;

fn parse_session_output(body: &Value) -> (Vec<Value>, String) {
    let files = body
        .get("files")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .take(MAX_OUTPUT_FILES)
                .filter_map(|entry| {
                    let name = entry
                        .get("file_name")
                        .or_else(|| entry.get("fileName"))
                        .and_then(Value::as_str)?;
                    let url = entry
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|u| {
                            Url::parse(u)
                                .map(|parsed| parsed.scheme() == "https")
                                .unwrap_or(false)
                        });
                    Some(match url {
                        Some(u) => json!({ "fileName": name, "url": u }),
                        None => json!({ "fileName": name }),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let raw_log = body
        .get("log")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let formatted_log = if raw_log.is_empty() {
        String::new()
    } else if let Ok(entries) = serde_json::from_str::<Vec<Value>>(raw_log) {
        let mut out = String::new();
        for entry in entries {
            let Some(data) = entry.get("data").and_then(Value::as_str) else {
                continue;
            };
            let prefix = entry
                .get("time")
                .and_then(Value::as_f64)
                .map(|secs| format!("[{secs:6.1}s] "))
                .unwrap_or_default();
            for line in data.lines() {
                if out.len() >= MAX_SESSION_LOG_CHARS {
                    break;
                }
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&prefix);
                out.push_str(line);
            }
            if out.len() >= MAX_SESSION_LOG_CHARS {
                out.push_str("\n… (log truncated)");
                break;
            }
        }
        out
    } else {
        raw_log.chars().take(MAX_SESSION_LOG_CHARS).collect()
    };

    (files, formatted_log)
}

fn ensure_ipynb_json(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        if val.get("cells").and_then(Value::as_array).is_some() {
            return trimmed.to_string();
        }
    }
    let lines: Vec<String> = raw
        .split_inclusive('\n')
        .map(ToString::to_string)
        .collect();
    json!({
        "nbformat": 4,
        "nbformat_minor": 4,
        "metadata": {
            "kernelspec": {
                "display_name": "Python 3",
                "language": "python",
                "name": "python3"
            },
            "language_info": {
                "name": "python"
            }
        },
        "cells": [
            {
                "cell_type": "code",
                "execution_count": null,
                "metadata": {},
                "outputs": [],
                "source": lines
            }
        ]
    })
    .to_string()
}

fn notebook_args(reference: &str, version: Option<&str>) -> Result<Value> {
    ensure!(valid_notebook(reference), "Invalid notebook reference.");
    let (owner, slug) = reference
        .split_once('/')
        .expect("validated notebook reference");
    let mut request = json!({"userName": owner, "kernelSlug": slug});
    if let Some(version) = version {
        request["versionLabel"] = json!(version);
    }
    Ok(request)
}

async fn read_limited(mut response: reqwest::Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= MAX_PROVIDER_BYTES,
            "Provider response exceeds the size limit."
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn decode_mcp_result(bytes: &[u8], id: &str) -> Result<Value, McpError> {
    let text = std::str::from_utf8(bytes).map_err(|_| McpError::Transport)?;
    let envelope = if text.trim_start().starts_with('{') {
        serde_json::from_str::<Value>(text)
            .ok()
            .filter(|v| v["id"] == id)
    } else {
        text.replace("\r\n", "\n").split("\n\n").find_map(|event| {
            let data = event
                .lines()
                .filter_map(|line| line.strip_prefix("data:").map(str::trim_start))
                .collect::<Vec<_>>()
                .join("\n");
            serde_json::from_str::<Value>(&data)
                .ok()
                .filter(|v| v["id"] == id)
        })
    }
    .ok_or(McpError::Transport)?;
    let result = envelope.get("result").ok_or(McpError::Transport)?;
    let payload = result
        .get("content")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find_map(|item| {
                (item["type"] == "text")
                    .then(|| item["text"].as_str())
                    .flatten()
            })
        })
        .unwrap_or_default();
    if result["isError"] == true {
        let clean_detail: String = payload
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(180)
            .collect();
        let message = clean_detail.to_ascii_lowercase();
        return Err(match message.as_str() {
            "unauthenticated" | "permission denied" | "forbidden" => McpError::Unauthorized,
            _ if message.contains("was denied") => McpError::Unauthorized,
            _ if message.contains("not found") && !message.contains("permission") => {
                McpError::NotFound
            }
            _ => McpError::Rejected(clean_detail),
        });
    }
    if let Some(value) = result
        .get("structuredContent")
        .filter(|value| value.is_object())
    {
        return Ok(value.clone());
    }
    serde_json::from_str::<Value>(payload)
        .ok()
        .filter(Value::is_object)
        .ok_or(McpError::Transport)
}

fn source_url(repo: &str, path: &str, revision: &str) -> Result<Url> {
    let valid_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    let (owner, repository) = repo
        .split_once('/')
        .ok_or_else(|| anyhow!("Provide a public GitHub repository as owner/repo."))?;
    ensure!(
        valid_part(owner) && valid_part(repository) && repo.len() <= 200,
        "Invalid GitHub repository."
    );
    ensure!(
        path.len() <= 512 && path.ends_with(".ipynb") && path.split('/').all(valid_part),
        "Provide a GitHub .ipynb path."
    );
    ensure!(
        valid_revision(revision),
        "Provide an immutable 40-character Git commit SHA."
    );
    Ok(Url::parse(&format!(
        "https://raw.githubusercontent.com/{repo}/{revision}/{path}"
    ))?)
}

async fn fetch_notebook_source(
    state: &AppState,
    user_id: &str,
    client: &reqwest::Client,
    repo: &str,
    path: &str,
    revision: &str,
) -> Result<String> {
    let raw_url = source_url(repo, path, revision)?;
    let public_bytes = match client.get(raw_url).send().await {
        Ok(resp) if resp.status().is_success() => Some(
            read_limited(resp)
                .await
                .map_err(|_| anyhow!("Could not read the notebook source or it exceeds the size limit."))?,
        ),
        _ => None,
    };
    let bytes = match public_bytes {
        Some(b) => b,
        None => crate::github_conn::fetch_raw_file_for_user(state, user_id, repo, path, revision)
            .await
            .map_err(|_| {
                anyhow!(
                    "Could not read the notebook at that GitHub commit. Verify the repository (or connected GitHub token) has access and the path exists."
                )
            })?,
    };
    let source = String::from_utf8(bytes).map_err(|_| anyhow!("Notebook source must be UTF-8."))?;
    let notebook: Value =
        serde_json::from_str(&source).map_err(|_| anyhow!("Invalid notebook JSON."))?;
    ensure!(
        notebook["nbformat"] == 4 && notebook["cells"].is_array(),
        "Only nbformat 4 notebooks are supported."
    );
    Ok(source)
}

#[derive(Deserialize)]
pub struct ListNotebooksQuery {
    pub page: Option<u32>,
    pub page_size: Option<u32>,
    pub search: Option<String>,
    pub notebook: Option<String>,
    pub group: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdatePrefsInput {
    pub favorite_notebooks: Vec<String>,
}

#[derive(Deserialize)]
pub struct ApprovalRequest {
    pub connection_id: String,
    pub action: String,
    pub target: String,
    #[serde(default)]
    pub source_repo: String,
    #[serde(default)]
    pub source_path: String,
    pub revision: String,
    #[serde(default = "default_cpu")]
    pub accelerator: String,
    #[serde(default)]
    pub dataset_sources: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct SubmitKaggleRun {
    pub connection_id: String,
    pub action: String,
    pub target: String,
    #[serde(default)]
    pub source_repo: String,
    #[serde(default)]
    pub source_path: String,
    pub revision: String,
    #[serde(default = "default_cpu")]
    pub accelerator: String,
    #[serde(default)]
    pub dataset_sources: Option<Vec<String>>,
    pub idempotency_key: String,
    pub approval_id: Option<String>,
}

#[derive(Deserialize)]
pub struct LinkWandbInput {
    pub project: String,
    pub run_id: String,
    pub artifact_version: String,
    pub url: Option<String>,
    #[serde(default = "default_wandb_linked")]
    pub status: String,
}

/// Canonicalises attached dataset references (`owner/slug`): lowercase,
/// deduplicated and sorted so approvals and idempotency hashes are stable.
/// `None` keeps the notebook's existing datasets; `Some(vec![])` detaches all.
fn normalize_datasets(input: Option<&[String]>) -> Result<Option<Vec<String>>, String> {
    let Some(list) = input else {
        return Ok(None);
    };
    if list.len() > 20 {
        return Err("Attach at most 20 datasets.".to_string());
    }
    let mut out: Vec<String> = Vec::new();
    for item in list {
        let norm = item.trim().to_lowercase();
        if norm.is_empty() {
            continue;
        }
        if !valid_notebook(&norm) {
            return Err(format!(
                "Dataset \"{norm}\" must use owner/dataset-slug format."
            ));
        }
        if !out.contains(&norm) {
            out.push(norm);
        }
    }
    out.sort();
    Ok(Some(out))
}

fn datasets_json(datasets: &Option<Vec<String>>) -> Option<Value> {
    datasets.as_ref().map(|list| json!(list))
}

fn datasets_from_json(value: &Option<Value>) -> Option<Vec<String>> {
    value.as_ref().and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    })
}

fn default_cpu() -> String {
    "cpu".to_string()
}

fn default_wandb_linked() -> String {
    "linked".to_string()
}

async fn load_connection_creds(
    state: &AppState,
    user_id: &str,
    connection_id: &str,
) -> Result<(String, KaggleCredentials, Vec<u8>), (StatusCode, String)> {
    let service = state.kaggle.as_ref().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            "Kaggle connections are unavailable.".to_string(),
        )
    })?;
    let row = query(
        "SELECT kaggle_username, sealed_token FROM kaggle_connections WHERE id = $1 AND user_id = $2",
    )
    .bind(connection_id)
    .bind(user_id)
    .fetch_optional(state.db.pool())
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Database error.".to_string()))?
    .ok_or_else(|| (StatusCode::NOT_FOUND, "Kaggle connection not found.".to_string()))?;

    let kaggle_username: String = row.try_get("kaggle_username").unwrap_or_default();
    let sealed: Vec<u8> = row.get("sealed_token");
    let raw = unseal(&service.0.key, user_id, connection_id, sealed.clone()).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not decrypt token.".to_string(),
        )
    })?;
    let creds = KaggleCredentials::from_token(&raw)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok((kaggle_username, creds, sealed))
}

pub async fn verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to verify a Kaggle account.",
        );
    };
    let (_, creds, sealed) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let client = &service.0.client;
    let verified_username = match client.verify_identity(&creds).await {
        Ok(u) => u,
        Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
    };
    match query(
        "UPDATE kaggle_connections kc
         SET kaggle_username = $1,
             label = CASE
                 WHEN (kc.label = 'Kaggle' OR kc.label ~ '^Kaggle [0-9]+$')
                      AND NOT EXISTS (
                          SELECT 1 FROM kaggle_connections other
                          WHERE other.user_id = kc.user_id AND other.id <> kc.id AND other.label = $1
                      )
                 THEN $1
                 ELSE kc.label
             END,
             checked_at = NOW(),
             updated_at = NOW()
         WHERE kc.id = $2 AND kc.user_id = $3 AND kc.sealed_token = $4",
    )
    .bind(&verified_username)
    .bind(&id)
    .bind(&user)
    .bind(sealed)
    .execute(state.db.pool())
    .await
    {
        Ok(r) if r.rows_affected() == 1 => (
            StatusCode::OK,
            Json(json!({ "ok": true, "kaggle_username": verified_username })),
        ),
        Ok(_) => error(
            StatusCode::CONFLICT,
            "The connection changed during verification. Verify it again.",
        ),
        Err(_) => database_error(),
    }
}

pub async fn notebooks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ListNotebooksQuery>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to list Kaggle notebooks.",
        );
    };
    let (kaggle_username, creds, _) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let client = &service.0.client;

    if let Some(exact) = q
        .notebook
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match client.inspect_notebook(&creds, exact).await {
            Ok(detail) => {
                return (
                    StatusCode::OK,
                    Json(json!({
                        "ok": true,
                        "connection_id": id,
                        "kaggle_username": kaggle_username,
                        "notebook": detail
                    })),
                )
            }
            Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
        }
    }

    let page = q.page.unwrap_or(1).max(1);
    let page_size = q.page_size.unwrap_or(20).clamp(1, 50);
    let search = q.search.as_deref().unwrap_or("");
    let group = match q.group.as_deref().map(str::trim).unwrap_or("mine") {
        "shared" | "collaboration" | "Collaboration" | "COLLABORATION" => "Collaboration",
        _ => "Profile",
    };
    match client
        .list_notebooks_with_group(&creds, group, page, page_size, search)
        .await
    {
        Ok(list) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "connection_id": id,
                "kaggle_username": kaggle_username,
                "page": page,
                "notebooks": list
            })),
        ),
        Err(err) => error(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

#[derive(Deserialize)]
pub struct NotebookDetailQuery {
    notebook: String,
}

pub async fn notebook_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<NotebookDetailQuery>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to open Kaggle notebooks.",
        );
    };
    let reference = q.notebook.trim().to_lowercase();
    if !valid_notebook(&reference) {
        return error(StatusCode::BAD_REQUEST, "Use owner/slug for the notebook reference.");
    }
    let (kaggle_username, creds, _) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    match service.0.client.read_notebook_detail(&creds, &reference).await {
        Ok(detail) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "connection_id": id,
                "kaggle_username": kaggle_username,
                "notebook": detail,
            })),
        ),
        Err(err) => error(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

pub async fn notebook_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<NotebookDetailQuery>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to check Kaggle notebook status.",
        );
    };
    let reference = q.notebook.trim().to_lowercase();
    if !valid_notebook(&reference) {
        return error(StatusCode::BAD_REQUEST, "Use owner/slug for the notebook reference.");
    }
    let (_, creds, _) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    match service
        .0
        .client
        .read_notebook_session_status(&creds, &reference)
        .await
    {
        Ok(session) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "connection_id": id,
                "session": session,
            })),
        ),
        Err(err) => error(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

fn default_notebook_accel() -> String {
    "gpu".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub struct SaveNotebookInput {
    action: String,
    target: String,
    #[serde(default)]
    title: String,
    source: String,
    #[serde(default = "default_notebook_accel")]
    accelerator: String,
    #[serde(default = "default_true")]
    enable_internet: bool,
    #[serde(default)]
    dataset_data_sources: Option<Vec<String>>,
}

pub async fn save_notebook_direct(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<SaveNotebookInput>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to save Kaggle notebooks.",
        );
    };
    let action = input.action.trim().to_lowercase();
    if action != "create" && action != "push" {
        return error(StatusCode::BAD_REQUEST, "Action must be 'create' or 'push'.");
    }
    let accel = input.accelerator.trim().to_lowercase();
    if !valid_accelerator(&accel) {
        return error(StatusCode::BAD_REQUEST, "Accelerator must be cpu, gpu, or tpu.");
    }
    if input.source.trim().is_empty() || input.source.len() > 2_000_000 {
        return error(StatusCode::BAD_REQUEST, "Notebook source must be between 1 byte and 2 MB.");
    }
    let clean_datasets = match input.dataset_data_sources {
        Some(list) => {
            let mut out = Vec::new();
            for item in list.into_iter().take(20) {
                let norm = item.trim().to_lowercase();
                if norm.is_empty() {
                    continue;
                }
                if !valid_notebook(&norm) {
                    return error(
                        StatusCode::BAD_REQUEST,
                        "Attached dataset references must use owner/dataset-slug format.",
                    );
                }
                if !out.contains(&norm) {
                    out.push(norm);
                }
            }
            Some(out)
        }
        None => None,
    };
    let (kaggle_username, creds, _) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let raw_target = input.target.trim().to_lowercase();
    let target = if raw_target.contains('/') {
        raw_target
    } else if !kaggle_username.is_empty() {
        format!("{}/{}", kaggle_username.to_lowercase(), raw_target)
    } else {
        raw_target
    };
    if !valid_notebook(&target) {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a valid notebook slug (e.g. my-experiment or owner/my-experiment).",
        );
    }
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    match service
        .0
        .client
        .save_notebook_source(
            &creds,
            &target,
            &action,
            input.title.trim(),
            &accel,
            input.enable_internet,
            clean_datasets.as_deref(),
            &input.source,
        )
        .await
    {
        KaggleSubmitOutcome::Accepted { external_id, url } => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "reference": target,
                "version": external_id,
                "url": url,
            })),
        ),
        KaggleSubmitOutcome::Ambiguous => (
            StatusCode::ACCEPTED,
            Json(json!({
                "ok": true,
                "reference": target,
                "url": format!("https://www.kaggle.com/code/{target}"),
                "pending": true,
            })),
        ),
        KaggleSubmitOutcome::Throttled => error(
            StatusCode::TOO_MANY_REQUESTS,
            "Kaggle rate-limited this save. Wait a moment and try again.",
        ),
        KaggleSubmitOutcome::Rejected(msg) => error(StatusCode::BAD_GATEWAY, &msg),
    }
}

#[derive(Deserialize)]
pub struct SearchDatasetsQuery {
    #[serde(default)]
    search: String,
    page: Option<u32>,
    group: Option<String>,
}

pub async fn datasets(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<SearchDatasetsQuery>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to browse Kaggle datasets.",
        );
    };
    let search = q.search.trim();
    if search.len() > 120 {
        return error(
            StatusCode::BAD_REQUEST,
            "Dataset search term must be 120 characters or fewer.",
        );
    }
    let group_key = q.group.as_deref().map(str::trim).unwrap_or("my");
    let group_enum = match group_key {
        "private" | "myPrivate" | "MyPrivate" => "MyPrivate",
        "shared" | "collaboration" | "Collaboration" => "Collaboration",
        "public" | "Public" => "Public",
        _ => "My",
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let (_, creds, _) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    if !state.kaggle_limit.allow(&user, 30, 60).await {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "Wait before searching again.",
        );
    }
    let page = q.page.unwrap_or(1).clamp(1, 100);
    let result = match service
        .0
        .client
        .search_datasets(&creds, group_enum, search, page)
        .await
    {
        Ok(datasets) if datasets.is_empty() && group_enum == "Collaboration" && page == 1 => {
            service
                .0
                .client
                .search_datasets(&creds, "UserSharedWithMe", search, page)
                .await
                .or(Ok(datasets))
        }
        other => other,
    };
    match result {
        Ok(datasets) => (
            StatusCode::OK,
            Json(json!({"ok": true, "datasets": datasets, "page": page, "group": group_key})),
        ),
        Err(err) => error(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

#[derive(Deserialize)]
pub struct DatasetDetailQuery {
    dataset: String,
}

pub async fn dataset_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DatasetDetailQuery>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to inspect Kaggle datasets.",
        );
    };
    let reference = q.dataset.trim().to_lowercase();
    if !valid_notebook(&reference) {
        return error(StatusCode::BAD_REQUEST, "Use owner/slug for the dataset reference.");
    }
    let (_, creds, _) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    match service.0.client.read_dataset_detail(&creds, &reference).await {
        Ok(detail) => (
            StatusCode::OK,
            Json(json!({"ok": true, "dataset": detail})),
        ),
        Err(err) => error(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

pub async fn update_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<UpdatePrefsInput>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to update preferences.");
    };
    for nb in &input.favorite_notebooks {
        if !valid_notebook(nb) {
            return error(
                StatusCode::BAD_REQUEST,
                "Invalid notebook reference in favorites.",
            );
        }
    }
    match query(
        "UPDATE kaggle_connections SET favorite_notebooks = $1, updated_at = NOW()
         WHERE id = $2 AND user_id = $3",
    )
    .bind(json!(input.favorite_notebooks))
    .bind(&id)
    .bind(&user)
    .execute(state.db.pool())
    .await
    {
        Ok(r) if r.rows_affected() == 1 => (StatusCode::OK, Json(json!({ "ok": true }))),
        Ok(_) => error(StatusCode::NOT_FOUND, "Connection not found."),
        Err(_) => database_error(),
    }
}

pub async fn create_approval(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ApprovalRequest>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to approve a Kaggle run.");
    };
    match issue_approval_core(&state, &user, &req).await {
        Ok(approval) => (
            StatusCode::CREATED,
            Json(json!({ "ok": true, "approval": approval })),
        ),
        Err((code, msg)) => error(code, &msg),
    }
}

async fn issue_approval_core(
    state: &AppState,
    user_id: &str,
    req: &ApprovalRequest,
) -> Result<KaggleApproval, (StatusCode, String)> {
    if !matches!(req.action.as_str(), "create" | "push") {
        return Err((
            StatusCode::BAD_REQUEST,
            "Action must be create or push.".to_string(),
        ));
    }
    if !valid_notebook(&req.target) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Target must be owner/slug.".to_string(),
        ));
    }
    if !valid_accelerator(&req.accelerator) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Unsupported Kaggle accelerator.".to_string(),
        ));
    }
    if let Err(err) = source_url(&req.source_repo, &req.source_path, &req.revision) {
        return Err((StatusCode::BAD_REQUEST, err.to_string()));
    }
    let (kaggle_username, creds, _) =
        load_connection_creds(state, user_id, &req.connection_id).await?;
    let target_owner = req.target.split_once('/').map(|(o, _)| o).unwrap_or("");
    if kaggle_username.is_empty() || target_owner != kaggle_username {
        return Err((
            StatusCode::FORBIDDEN,
            "Write target must belong to the verified Kaggle account.".to_string(),
        ));
    }
    let datasets = normalize_datasets(req.dataset_sources.as_deref())
        .map_err(|msg| (StatusCode::BAD_REQUEST, msg))?;
    if let (Some(list), Some(service)) = (datasets.as_deref(), state.kaggle.as_ref()) {
        service
            .0
            .client
            .check_datasets(&creds, &kaggle_username, list)
            .await
            .map_err(|msg| (StatusCode::UNPROCESSABLE_ENTITY, msg))?;
    }
    let id = format!("kga_{}", Uuid::new_v4());
    let expires_at = Utc::now() + ChronoDuration::minutes(5);
    let row = query(
        "INSERT INTO kaggle_approvals (id, user_id, connection_id, action, target, source_repo, source_path, revision, accelerator, expires_at, dataset_sources)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
         RETURNING *",
    )
    .bind(&id)
    .bind(user_id)
    .bind(&req.connection_id)
    .bind(&req.action)
    .bind(&req.target)
    .bind(&req.source_repo)
    .bind(&req.source_path)
    .bind(&req.revision)
    .bind(&req.accelerator)
    .bind(expires_at)
    .bind(datasets_json(&datasets))
    .fetch_one(state.db.pool())
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Could not issue approval.".to_string()))?;
    Ok(KaggleApproval::from_row(row))
}

pub async fn submit_run(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SubmitKaggleRun>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to submit a Kaggle run.");
    };
    match submit_run_core(&state, &user, &req, false).await {
        Ok(run) => (
            StatusCode::ACCEPTED,
            Json(json!({ "ok": true, "run": run })),
        ),
        Err((code, msg)) => error(code, &msg),
    }
}

async fn submit_run_core(
    state: &AppState,
    user_id: &str,
    req: &SubmitKaggleRun,
    require_approval: bool,
) -> Result<Run, (StatusCode, String)> {
    if !matches!(req.action.as_str(), "create" | "push") {
        return Err((
            StatusCode::BAD_REQUEST,
            "Action must be create or push.".to_string(),
        ));
    }
    if !valid_notebook(&req.target) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Target must be owner/slug.".to_string(),
        ));
    }
    if !valid_accelerator(&req.accelerator) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Unsupported Kaggle accelerator.".to_string(),
        ));
    }
    if let Err(err) = source_url(&req.source_repo, &req.source_path, &req.revision) {
        return Err((StatusCode::BAD_REQUEST, err.to_string()));
    }
    if req.idempotency_key.trim().is_empty() || req.idempotency_key.len() > 128 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid idempotency_key.".to_string(),
        ));
    }

    let (kaggle_username, _, _) = load_connection_creds(state, user_id, &req.connection_id).await?;
    let target_owner = req.target.split_once('/').map(|(o, _)| o).unwrap_or("");
    if kaggle_username.is_empty() || target_owner != kaggle_username {
        return Err((
            StatusCode::FORBIDDEN,
            "Target notebook must belong to the verified Kaggle account.".to_string(),
        ));
    }

    let datasets = normalize_datasets(req.dataset_sources.as_deref())
        .map_err(|msg| (StatusCode::BAD_REQUEST, msg))?;
    let datasets_value = datasets_json(&datasets);

    let mut tx = state.db.pool().begin().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Database error.".to_string(),
        )
    })?;
    query("SELECT pg_advisory_xact_lock(hashtextextended($1, 20483))")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Database lock failed.".to_string(),
            )
        })?;

    let workflow = format!("{}:{}", req.action, req.source_path.trim());
    let mut hasher = Sha256::new();
    for part in [
        "kaggle",
        &req.connection_id,
        &req.action,
        &req.target,
        &req.source_repo,
        &req.source_path,
        &req.revision,
        &req.accelerator,
        &datasets_value
            .as_ref()
            .map(Value::to_string)
            .unwrap_or_else(|| "inherit".to_string()),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0]);
    }
    let request_hash = format!("{:x}", hasher.finalize());

    if let Some(prev) = query("SELECT * FROM runs WHERE user_id = $1 AND idempotency_key = $2")
        .bind(user_id)
        .bind(&req.idempotency_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Idempotency check failed.".to_string(),
            )
        })?
    {
        let prev_hash: String = prev.get("request_hash");
        if prev_hash != request_hash {
            return Err((
                StatusCode::CONFLICT,
                "Idempotency key was already used with different parameters.".to_string(),
            ));
        }
        return Ok(Run::from_row(prev));
    }

    if require_approval || req.approval_id.is_some() {
        let approval_id = req
            .approval_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                (
                    StatusCode::FORBIDDEN,
                    "A valid Console approval_id is required.".to_string(),
                )
            })?;
        let consumed = query(
            "UPDATE kaggle_approvals
             SET consumed_at = NOW()
             WHERE id = $1
               AND user_id = $2
               AND connection_id = $3
               AND action = $4
               AND target = $5
               AND source_repo = $6
               AND source_path = $7
               AND revision = $8
               AND accelerator = $9
               AND dataset_sources IS NOT DISTINCT FROM $10
               AND consumed_at IS NULL
               AND expires_at > NOW()
             RETURNING id",
        )
        .bind(approval_id)
        .bind(user_id)
        .bind(&req.connection_id)
        .bind(&req.action)
        .bind(&req.target)
        .bind(&req.source_repo)
        .bind(&req.source_path)
        .bind(&req.revision)
        .bind(&req.accelerator)
        .bind(&datasets_value)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Approval check failed.".to_string(),
            )
        })?;
        if consumed.is_none() {
            return Err((
                StatusCode::FORBIDDEN,
                "Approval is missing, expired, already used, or does not match parameters."
                    .to_string(),
            ));
        }
    }

    let id = format!("run_{}", Uuid::new_v4());
    let corr = format!("pluxa-kg-{}", &id[4..16]);
    let row = query(
        "INSERT INTO runs (id, user_id, provider, target, workflow, git_ref, revision, idempotency_key, request_hash, correlation_id, connection_id, accelerator, wandb_status, dataset_sources)
         VALUES ($1, $2, 'kaggle', $3, $4, $5, $6, $7, $8, $9, $10, $11, 'none', $12)
         RETURNING *",
    )
    .bind(&id)
    .bind(user_id)
    .bind(&req.target)
    .bind(&workflow)
    .bind(&req.source_repo)
    .bind(&req.revision)
    .bind(&req.idempotency_key)
    .bind(&request_hash)
    .bind(&corr)
    .bind(&req.connection_id)
    .bind(&req.accelerator)
    .bind(&datasets_value)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Could not save Kaggle run.".to_string()))?;

    let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, 'queued', $2)")
        .bind(&id)
        .bind(format!("Admitted for Kaggle ({})", req.accelerator))
        .execute(&mut *tx)
        .await;
    tx.commit().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not commit Kaggle run.".to_string(),
        )
    })?;
    Ok(Run::from_row(row))
}

pub async fn link_wandb(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<LinkWandbInput>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to link W&B artifacts.");
    };
    if !matches!(input.status.as_str(), "linked" | "missing" | "failed") {
        return error(StatusCode::BAD_REQUEST, "Invalid W&B publication status.");
    }
    if let Some(url) = input.url.as_deref().filter(|s| !s.is_empty()) {
        if Url::parse(url)
            .map(|u| u.scheme() != "https")
            .unwrap_or(true)
        {
            return error(StatusCode::BAD_REQUEST, "W&B URL must use https.");
        }
    }
    let row = query(
        "UPDATE runs
         SET wandb_project = $1,
             wandb_run_id = $2,
             wandb_artifact_version = $3,
             wandb_url = $4,
             wandb_status = $5
         WHERE id = $6 AND user_id = $7
         RETURNING *",
    )
    .bind(input.project.trim())
    .bind(input.run_id.trim())
    .bind(input.artifact_version.trim())
    .bind(input.url.as_deref().map(str::trim))
    .bind(&input.status)
    .bind(&id)
    .bind(&user)
    .fetch_optional(state.db.pool())
    .await;

    match row {
        Ok(Some(r)) => {
            let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, $3)")
                .bind(&id)
                .bind(r.get::<String, _>("status"))
                .bind(format!(
                    "W&B artifact {}: {}/{} ({})",
                    input.status,
                    input.project.trim(),
                    input.run_id.trim(),
                    input.artifact_version.trim()
                ))
                .execute(state.db.pool())
                .await;
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "run": Run::from_row(r) })),
            )
        }
        Ok(None) => error(StatusCode::NOT_FOUND, "Run not found."),
        Err(_) => database_error(),
    }
}

pub async fn worker(state: AppState) {
    let mut interval = tokio::time::interval(Duration::from_secs(3));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if let Err(err) = step(&state).await {
            tracing::error!(%err, "Kaggle run worker error");
        }
    }
}

async fn step(state: &AppState) -> Result<()> {
    query(
        "WITH expired AS (
            UPDATE runs SET status = 'unknown', lease_token = NULL, lease_until = NULL,
                finished_at = NOW(), error = 'Kaggle submission lease expired. Review the remote notebook before retrying.'
            WHERE provider = 'kaggle' AND status = 'dispatching' AND lease_until <= NOW()
            RETURNING id, error
         )
         INSERT INTO run_events (run_id, status, detail)
         SELECT id, 'unknown', error FROM expired",
    ).execute(state.db.pool()).await?;
    query(
        "UPDATE runs SET lease_token = NULL, lease_until = NULL
         WHERE provider = 'kaggle' AND status IN ('running', 'reconciling') AND lease_until <= NOW()",
    ).execute(state.db.pool()).await?;
    let lease = Uuid::new_v4().to_string();
    let Some(row) = query(
        "UPDATE runs
         SET status = CASE WHEN status = 'queued' THEN 'dispatching' ELSE status END,
             attempt = CASE WHEN status = 'queued' THEN attempt + 1 ELSE attempt END,
             lease_token = $1,
             lease_until = NOW() + INTERVAL '75 seconds'
         WHERE id = (
             SELECT id FROM runs
             WHERE provider = 'kaggle'
               AND status IN ('queued', 'reconciling', 'running')
               AND lease_until IS NULL
               AND next_poll_at <= NOW()
             ORDER BY next_poll_at ASC, created_at ASC
             LIMIT 1 FOR UPDATE SKIP LOCKED
         )
         RETURNING *",
    )
    .bind(&lease)
    .fetch_optional(state.db.pool())
    .await?
    else {
        return Ok(());
    };

    let run = Run::from_row(row);
    let Some(conn_id) = run.connection_id.as_deref() else {
        finish_kaggle_run(
            state,
            &run.id,
            &lease,
            "failed",
            None,
            Some("Missing connection_id"),
            None,
        )
        .await?;
        return Ok(());
    };
    let (username, creds, _) = match load_connection_creds(state, &run.user_id, conn_id).await {
        Ok(pair) => pair,
        Err((_, msg)) => {
            finish_kaggle_run(state, &run.id, &lease, "failed", None, Some(&msg), None).await?;
            return Ok(());
        }
    };
    let client = &state
        .kaggle
        .as_ref()
        .ok_or_else(|| anyhow!("Kaggle connections are unavailable."))?
        .0
        .client;

    if run.status == "dispatching" {
        let (action, source_path) = run.workflow.split_once(':').unwrap_or(("push", ""));
        let accel = run.accelerator.as_deref().unwrap_or("cpu");
        if username.is_empty()
            || run.target.split_once('/').map(|(owner, _)| owner) != Some(username.as_str())
        {
            finish_kaggle_run(
                state,
                &run.id,
                &lease,
                "failed",
                None,
                Some("The target does not belong to the verified Kaggle connection."),
                None,
            )
            .await?;
            return Ok(());
        }
        let source = match fetch_notebook_source(
            state,
            &run.user_id,
            &client.http,
            &run.git_ref,
            source_path,
            &run.revision,
        )
        .await
        {
                Ok(source) => source,
                Err(error) => {
                    finish_kaggle_run(
                        state,
                        &run.id,
                        &lease,
                        "failed",
                        None,
                        Some(&error.to_string()),
                        None,
                    )
                    .await?;
                    return Ok(());
                }
            };
        let datasets = datasets_from_json(&run.dataset_sources);
        if let Some(list) = datasets.as_deref() {
            if let Err(msg) = client.check_datasets(&creds, &username, list).await {
                finish_kaggle_run(state, &run.id, &lease, "failed", None, Some(&msg), None)
                    .await?;
                return Ok(());
            }
        }
        match client
            .push_notebook(&creds, &run.target, action, accel, datasets.as_deref(), source)
            .await
        {
            KaggleSubmitOutcome::Accepted { external_id, .. } => {
                update_kaggle_run(
                    state,
                    &run.id,
                    &lease,
                    "running",
                    Some(&external_id),
                    None,
                    5,
                    Some("Dispatched to Kaggle"),
                )
                .await?;
            }
            KaggleSubmitOutcome::Throttled => {
                update_kaggle_run(
                    state,
                    &run.id,
                    &lease,
                    "queued",
                    None,
                    Some("Kaggle rate limited request"),
                    15,
                    Some("Rate limited by Kaggle; retrying"),
                )
                .await?;
            }
            KaggleSubmitOutcome::Ambiguous => {
                finish_kaggle_run(
                    state,
                    &run.id,
                    &lease,
                    "unknown",
                    None,
                    Some("Kaggle push outcome was ambiguous; review before retrying"),
                    None,
                )
                .await?;
            }
            KaggleSubmitOutcome::Rejected(reason) => {
                finish_kaggle_run(state, &run.id, &lease, "failed", None, Some(&reason), None)
                    .await?;
            }
        }
        return Ok(());
    }

    let Some(version) = run
        .external_id
        .as_deref()
        .and_then(|value| value.strip_prefix('v').unwrap_or(value).parse::<u32>().ok())
        .filter(|version| *version > 0)
    else {
        finish_kaggle_run(
            state,
            &run.id,
            &lease,
            "unknown",
            None,
            Some("Kaggle did not confirm the notebook version."),
            None,
        )
        .await?;
        return Ok(());
    };
    match client
        .inspect_notebook_version(&creds, &run.target, Some(&format!("v{version}")))
        .await
    {
        Ok(detail) => {
            let raw_status = detail
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_lowercase();
            let files = detail.get("files").cloned();
            if raw_status == "complete" || raw_status == "completed" {
                finish_kaggle_run(state, &run.id, &lease, "completed", None, None, files).await?;
            } else if raw_status == "error" || raw_status == "failed" {
                let msg = detail
                    .get("failure_message")
                    .and_then(Value::as_str)
                    .unwrap_or("Kaggle execution failed");
                finish_kaggle_run(state, &run.id, &lease, "failed", None, Some(msg), files).await?;
            } else if matches!(
                raw_status.as_str(),
                "cancelled" | "canceled" | "cancel_acknowledged"
            ) {
                finish_kaggle_run(state, &run.id, &lease, "cancelled", None, None, files).await?;
            } else {
                update_kaggle_run(state, &run.id, &lease, "running", None, None, 8, None).await?;
            }
        }
        Err(_) => {
            update_kaggle_run(state, &run.id, &lease, "running", None, None, 10, None).await?;
        }
    }
    Ok(())
}

async fn update_kaggle_run(
    state: &AppState,
    id: &str,
    lease: &str,
    status: &str,
    external_id: Option<&str>,
    err: Option<&str>,
    poll_secs: i64,
    event_detail: Option<&str>,
) -> Result<()> {
    let mut tx = state.db.pool().begin().await?;
    query(
        "UPDATE runs
         SET status = $1,
             external_id = COALESCE($2, external_id),
             error = $3,
             poll_count = poll_count + 1,
             next_poll_at = NOW() + make_interval(secs => $4),
             lease_token = NULL,
             lease_until = NULL
         WHERE id = $5 AND lease_token = $6",
    )
    .bind(status)
    .bind(external_id)
    .bind(err)
    .bind(poll_secs as f64)
    .bind(id)
    .bind(lease)
    .execute(&mut *tx)
    .await?;
    if let Some(detail) = event_detail {
        query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(status)
            .bind(detail)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn finish_kaggle_run(
    state: &AppState,
    id: &str,
    lease: &str,
    status: &str,
    external_id: Option<&str>,
    err: Option<&str>,
    output_files: Option<Value>,
) -> Result<()> {
    let mut tx = state.db.pool().begin().await?;
    query(
        "UPDATE runs
         SET status = $1,
             external_id = COALESCE($2, external_id),
             error = $3,
             output_files = COALESCE($4, output_files),
             finished_at = NOW(),
             lease_token = NULL,
             lease_until = NULL
         WHERE id = $5 AND lease_token = $6",
    )
    .bind(status)
    .bind(external_id)
    .bind(err)
    .bind(output_files)
    .bind(id)
    .bind(lease)
    .execute(&mut *tx)
    .await?;
    let detail = err.unwrap_or(status);
    query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(status)
        .bind(detail)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct SubmitBatchItem {
    pub connection_id: String,
    pub action: String,
    pub target: String,
    #[serde(default)]
    pub source_repo: String,
    #[serde(default)]
    pub source_path: String,
    pub revision: String,
    #[serde(default = "default_cpu")]
    pub accelerator: String,
    #[serde(default)]
    pub dataset_sources: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct SubmitBatchRequest {
    pub idempotency_key: String,
    pub items: Vec<SubmitBatchItem>,
}

pub async fn submit_batch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(batch): Json<SubmitBatchRequest>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to submit Kaggle runs.");
    };
    if batch.items.is_empty() || batch.items.len() > 8 {
        return error(StatusCode::BAD_REQUEST, "Provide between 1 and 8 parallel run targets.");
    }
    if batch.idempotency_key.trim().is_empty() || batch.idempotency_key.len() > 96 {
        return error(StatusCode::BAD_REQUEST, "Invalid batch idempotency_key.");
    }
    let mut runs = Vec::with_capacity(batch.items.len());
    for (idx, item) in batch.items.into_iter().enumerate() {
        let req = SubmitKaggleRun {
            connection_id: item.connection_id,
            action: item.action,
            target: item.target,
            source_repo: item.source_repo,
            source_path: item.source_path,
            revision: item.revision,
            accelerator: item.accelerator,
            dataset_sources: item.dataset_sources,
            idempotency_key: format!("{}:{}", batch.idempotency_key.trim(), idx),
            approval_id: None,
        };
        match submit_run_core(&state, &user, &req, false).await {
            Ok(run) => runs.push(run),
            Err((code, msg)) => return error(code, &msg),
        }
    }
    (StatusCode::ACCEPTED, Json(json!({ "ok": true, "runs": runs })))
}

async fn resolve_default_connection_id(
    state: &AppState,
    user_id: &str,
    provided: Option<&str>,
) -> Result<String> {
    if let Some(id) = provided.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(id.to_string());
    }
    let rows = query(
        "SELECT id, label, kaggle_username FROM kaggle_connections WHERE user_id = $1 ORDER BY label ASC",
    )
    .bind(user_id)
    .fetch_all(state.db.pool())
    .await?;
    ensure!(
        !rows.is_empty(),
        "No Kaggle account connected. Add one in Integrations → Accounts."
    );
    if rows.len() == 1 {
        return Ok(rows[0].get("id"));
    }
    let choices: Vec<String> = rows
        .into_iter()
        .map(|r| {
            let id: String = r.get("id");
            let label: String = r.get("label");
            let uname: String = r.try_get("kaggle_username").unwrap_or_default();
            if uname.is_empty() {
                format!("{label} ({id})")
            } else {
                format!("@{uname} / {label} ({id})")
            }
        })
        .collect();
    Err(anyhow!(
        "Multiple Kaggle accounts connected; specify connection_id from: {}",
        choices.join(", ")
    ))
}

pub async fn mcp_list_connections(
    state: &AppState,
    principal: &AuthPrincipal,
) -> Result<Value> {
    let rows = query(
        "SELECT id, label, notebook, kaggle_username, checked_at
         FROM kaggle_connections WHERE user_id = $1 ORDER BY label ASC",
    )
    .bind(&principal.user_id)
    .fetch_all(state.db.pool())
    .await?;
    let connections: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>("id"),
                "label": r.get::<String, _>("label"),
                "kaggle_username": r.try_get::<String, _>("kaggle_username").unwrap_or_default(),
                "default_notebook": r.get::<String, _>("notebook"),
                "checked_at": r.get::<Option<DateTime<Utc>>, _>("checked_at"),
            })
        })
        .collect();
    Ok(json!({ "connections": connections }))
}

pub async fn mcp_list_notebooks(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let conn_id = resolve_default_connection_id(
        state,
        &principal.user_id,
        args.get("connection_id").and_then(Value::as_str),
    )
    .await?;
    let (kaggle_username, creds, _) = load_connection_creds(state, &principal.user_id, &conn_id)
        .await
        .map_err(|(_, msg)| anyhow!(msg))?;
    let client = &state
        .kaggle
        .as_ref()
        .ok_or_else(|| anyhow!("Kaggle connections are unavailable."))?
        .0
        .client;
    if let Some(exact) = args
        .get("notebook")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let detail = client.inspect_notebook(&creds, exact).await?;
        return Ok(json!({
            "connection_id": conn_id,
            "kaggle_username": kaggle_username,
            "notebook": detail
        }));
    }
    let page = args.get("page").and_then(Value::as_u64).unwrap_or(1) as u32;
    let search = args.get("search").and_then(Value::as_str).unwrap_or("");
    let notebooks = client
        .list_owned_notebooks(&creds, page, 20, search)
        .await?;
    Ok(json!({
        "connection_id": conn_id,
        "kaggle_username": kaggle_username,
        "page": page,
        "notebooks": notebooks
    }))
}

pub async fn mcp_prepare_run(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let conn_id = resolve_default_connection_id(
        state,
        &principal.user_id,
        args.get("connection_id").and_then(Value::as_str),
    )
    .await?;
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("target (owner/slug) is required."))?
        .to_string();
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("push")
        .to_string();
    let source_repo = args
        .get("source_repo")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let source_path = args
        .get("source_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let accelerator = args
        .get("accelerator")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("cpu")
        .to_string();

    let requested_rev = args
        .get("revision")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    let revision = if !source_repo.is_empty() && requested_rev.len() < 40 {
        crate::github_conn::resolve_ref_for_user(state, &principal.user_id, &source_repo, requested_rev)
            .await
            .unwrap_or_else(|_| requested_rev.to_string())
    } else {
        requested_rev.to_string()
    };

    let dataset_args: Option<Vec<String>> = args.get("dataset_sources").and_then(Value::as_array).map(|items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect()
    });
    let req = ApprovalRequest {
        connection_id: conn_id,
        action,
        target,
        source_repo,
        source_path,
        revision,
        accelerator,
        dataset_sources: dataset_args,
    };
    let (kaggle_username, creds, _) =
        load_connection_creds(state, &principal.user_id, &req.connection_id)
            .await
            .map_err(|(_, msg)| anyhow!(msg))?;
    let datasets = normalize_datasets(req.dataset_sources.as_deref()).map_err(|msg| anyhow!(msg))?;
    if let (Some(list), Some(service)) = (datasets.as_deref(), state.kaggle.as_ref()) {
        service
            .0
            .client
            .check_datasets(&creds, &kaggle_username, list)
            .await
            .map_err(|msg| anyhow!(msg))?;
    }
    ensure!(
        valid_notebook(&req.target),
        "Target must be in owner/slug format."
    );
    let target_owner = req.target.split_once('/').map(|(o, _)| o).unwrap_or("");
    ensure!(
        kaggle_username.is_empty() || target_owner == kaggle_username,
        "Target must belong to the selected Kaggle account."
    );
    ensure!(
        valid_accelerator(&req.accelerator),
        "Unsupported accelerator."
    );
    ensure!(valid_revision(&req.revision), "Invalid source revision.");

    Ok(json!({
        "requires_console_approval": true,
        "console_url": format!("{}/console?tab=compute", state.config.public_url),
        "summary": {
            "connection_id": req.connection_id,
            "kaggle_username": kaggle_username,
            "action": req.action,
            "target": req.target,
            "source_repo": req.source_repo,
            "source_path": req.source_path,
            "revision": req.revision,
            "accelerator": req.accelerator,
            "dataset_sources": datasets
        }
    }))
}

pub async fn mcp_submit_run(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let req: SubmitKaggleRun = serde_json::from_value(args.clone())
        .map_err(|_| anyhow!("Provide connection_id, action, target, revision, accelerator, idempotency_key, and approval_id."))?;
    let run = submit_run_core(state, &principal.user_id, &req, true)
        .await
        .map_err(|(_, msg)| anyhow!(msg))?;
    Ok(json!({ "run": run }))
}

#[derive(Deserialize)]
pub struct McpRunBatchArgs {
    pub idempotency_key: String,
    pub items: Vec<SubmitBatchItem>,
    #[serde(default)]
    pub confirm: bool,
    #[serde(default)]
    pub approval_ids: Vec<String>,
}

fn validate_mcp_batch(batch: &McpRunBatchArgs) -> Result<()> {
    ensure!(
        !batch.items.is_empty() && batch.items.len() <= 8,
        "Provide between 1 and 8 parallel run targets."
    );
    ensure!(
        !batch.idempotency_key.trim().is_empty() && batch.idempotency_key.len() <= 96,
        "Invalid batch idempotency_key."
    );
    Ok(())
}

async fn batch_approval_request(
    state: &AppState,
    user_id: &str,
    item: &SubmitBatchItem,
) -> Result<ApprovalRequest> {
    let requested = item.revision.trim();
    let revision = if !item.source_repo.trim().is_empty() && requested.len() < 40 {
        crate::github_conn::resolve_ref_for_user(state, user_id, item.source_repo.trim(), requested)
            .await
            .map_err(|err| {
                anyhow!(
                    "Could not resolve revision '{requested}' for {}: {err}",
                    item.source_repo
                )
            })?
    } else {
        requested.to_string()
    };
    Ok(ApprovalRequest {
        connection_id: item.connection_id.clone(),
        action: item.action.clone(),
        target: item.target.clone(),
        source_repo: item.source_repo.clone(),
        source_path: item.source_path.clone(),
        revision,
        accelerator: item.accelerator.clone(),
        dataset_sources: item.dataset_sources.clone(),
    })
}

/// Two-phase MCP batch runner.
///
/// Phase 1 (`confirm=false`) validates every target, resolves each Git ref to
/// an immutable SHA, issues single-use approvals, and returns the plan plus
/// approval IDs. Phase 2 (`confirm=true`) consumes those approvals and queues
/// all runs in parallel. This keeps the human confirmation while reducing a
/// six-account launch to two tool calls.
pub async fn mcp_run_batch(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let batch: McpRunBatchArgs = serde_json::from_value(args.clone())
        .map_err(|_| anyhow!("Provide idempotency_key and items (1-8 run targets)."))?;
    validate_mcp_batch(&batch)?;

    let mut requests = Vec::with_capacity(batch.items.len());
    for item in &batch.items {
        requests.push(batch_approval_request(state, &principal.user_id, item).await?);
    }

    if !batch.confirm {
        let mut approval_ids = Vec::with_capacity(requests.len());
        let mut plan = Vec::with_capacity(requests.len());
        for req in &requests {
            let approval = issue_approval_core(state, &principal.user_id, req)
                .await
                .map_err(|(_, msg)| anyhow!(msg))?;
            plan.push(json!({
                "connection_id": req.connection_id,
                "target": req.target,
                "action": req.action,
                "source_repo": req.source_repo,
                "source_path": req.source_path,
                "revision": req.revision,
                "accelerator": req.accelerator,
                "dataset_sources": req.dataset_sources,
                "approval_id": approval.id.clone(),
            }));
            approval_ids.push(approval.id);
        }
        return Ok(json!({
            "requires_confirmation": true,
            "approval_ids": approval_ids,
            "expires_in_seconds": 300,
            "plan": plan,
            "instruction": "Review the plan, then call kaggle_run_batch again with confirm=true and the same approval_ids."
        }));
    }

    ensure!(
        batch.approval_ids.len() == requests.len(),
        "Provide one approval_id per item."
    );
    let mut results = Vec::with_capacity(requests.len());
    for (idx, (req, approval_id)) in requests.iter().zip(batch.approval_ids.iter()).enumerate() {
        let run_req = SubmitKaggleRun {
            connection_id: req.connection_id.clone(),
            action: req.action.clone(),
            target: req.target.clone(),
            source_repo: req.source_repo.clone(),
            source_path: req.source_path.clone(),
            revision: req.revision.clone(),
            accelerator: req.accelerator.clone(),
            dataset_sources: req.dataset_sources.clone(),
            idempotency_key: format!("{}:{}", batch.idempotency_key.trim(), idx),
            approval_id: Some(approval_id.clone()),
        };
        match submit_run_core(state, &principal.user_id, &run_req, true).await {
            Ok(run) => results.push(json!({
                "index": idx,
                "target": req.target,
                "run": run,
            })),
            Err((code, msg)) => results.push(json!({
                "index": idx,
                "target": req.target,
                "error": msg,
                "http_status": code.as_u16(),
            })),
        }
    }
    let submitted = results
        .iter()
        .filter(|item| item.get("run").is_some())
        .count();
    Ok(json!({
        "requires_confirmation": false,
        "submitted": submitted,
        "failed": results.len() - submitted,
        "results": results,
    }))
}

pub async fn mcp_get_run(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let run_id = args
        .get("run_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("run_id is required"))?;
    let row = query("SELECT * FROM runs WHERE id = $1 AND user_id = $2 AND provider = 'kaggle'")
        .bind(run_id)
        .bind(&principal.user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| anyhow!("Kaggle run not found"))?;
    let run = Run::from_row(row);
    Ok(json!({ "run": run }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dataset_sources() {
        assert_eq!(normalize_datasets(None), Ok(None));
        assert_eq!(normalize_datasets(Some(&[])), Ok(Some(vec![])));
        let input = vec![" Bob/Data ".to_string(), "alice/x".into(), "bob/data".into(), "".into()];
        assert_eq!(
            normalize_datasets(Some(&input)),
            Ok(Some(vec!["alice/x".to_string(), "bob/data".to_string()]))
        );
        assert!(normalize_datasets(Some(&["nope".to_string()])).is_err());
    }

    #[test]
    fn mcp_batch_validates_bounds_and_key() {
        let item = || SubmitBatchItem {
            connection_id: "c1".into(),
            action: "create".into(),
            target: "alice/nb".into(),
            source_repo: "org/repo".into(),
            source_path: "nb.ipynb".into(),
            revision: "a".repeat(40),
            accelerator: "gpu".into(),
            dataset_sources: None,
        };
        let valid = McpRunBatchArgs {
            idempotency_key: "batch-1".into(),
            items: vec![item()],
            confirm: false,
            approval_ids: vec![],
        };
        assert!(validate_mcp_batch(&valid).is_ok());

        let empty = McpRunBatchArgs {
            idempotency_key: "batch-1".into(),
            items: vec![],
            confirm: false,
            approval_ids: vec![],
        };
        assert!(validate_mcp_batch(&empty).is_err());

        let too_many = McpRunBatchArgs {
            idempotency_key: "batch-1".into(),
            items: (0..9).map(|_| item()).collect(),
            confirm: false,
            approval_ids: vec![],
        };
        assert!(validate_mcp_batch(&too_many).is_err());

        let bad_key = McpRunBatchArgs {
            idempotency_key: " ".into(),
            items: vec![item()],
            confirm: false,
            approval_ids: vec![],
        };
        assert!(validate_mcp_batch(&bad_key).is_err());
    }

    #[test]
    fn save_kernel_outcome_parses_versions_and_rejects_invalid_sources() {
        let accepted = save_kernel_outcome(
            json!({"versionNumber": 7, "invalidDatasetSources": []}),
            "alice/train-one",
        );
        assert!(matches!(
            accepted,
            KaggleSubmitOutcome::Accepted { ref external_id, .. } if external_id == "v7"
        ));

        let rejected = save_kernel_outcome(
            json!({"version_number": 8, "invalidDatasetSources": ["alice/missing"]}),
            "alice/train-one",
        );
        assert!(matches!(
            rejected,
            KaggleSubmitOutcome::Rejected(ref msg) if msg.contains("alice/missing")
        ));
    }

    #[test]
    fn rest_endpoint_is_derived_from_the_mcp_endpoint() {
        let production = KaggleClient::new(KAGGLE_MCP_URL).unwrap();
        assert_eq!(production.api_endpoint.as_str(), KAGGLE_API_URL);
        let local = KaggleClient::new("http://127.0.0.1:4317/mcp").unwrap();
        assert_eq!(local.api_endpoint.as_str(), "http://127.0.0.1:4317/api/v1/");
    }

    use axum::{routing::post, Router};
    use std::sync::Mutex;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn kaggle_client_publishes_via_rest_with_dataset_sources() {
        let rest_calls = Arc::new(Mutex::new(Vec::<Value>::new()));
        let app = Router::new()
            .route("/mcp", post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers["authorization"], "Bearer KGAT_fixture");
                assert_eq!(headers["accept"], "application/json, text/event-stream");
                let request = &body["params"]["arguments"]["request"];
                let output = match body["params"]["name"].as_str().unwrap() {
                    "search_notebooks" => {
                        assert_eq!(request["group"], "Profile");
                        json!({"kernels":[{"ref":"alice/train-one","author":"Alice Example"},{"ref":"alice/eval-two"}]})
                    }
                    "search_datasets" => {
                        assert_eq!(request["group"], "My");
                        json!({"datasets":[{"ref":"alice/input","title":"Input","total_bytes":"486513","current_version_number":2}]})
                    }
                    "get_notebook_session_status" => {
                        assert_eq!(request["versionLabel"], "v7");
                        json!({"status":"COMPLETE"})
                    }
                    "list_notebook_session_output" => {
                        assert_eq!(request["versionLabel"], "v7");
                        json!({"files":[{"file_name":"metrics.json","url":"https://example.test/private"}]})
                    }
                    "get_notebook_info" => json!({"metadata":{
                        "id": 10, "ref":"alice/train-one","title":"Train One","language":"python",
                        "kernel_type":"notebook","is_private":true,"dataset_data_sources":["alice/input"]
                    }}),
                    other => panic!("unexpected Kaggle MCP tool {other}"),
                };
                let envelope = json!({"jsonrpc":"2.0","id":body["id"],
                    "result":{"isError":false,"content":[{"type":"text","text":output.to_string()}]}});
                (StatusCode::OK, [("content-type", "text/event-stream")], format!("event: message\r\ndata: {envelope}\r\n\r\n"))
            }))
            .route("/api/v1/kernels/push", post({
                let calls = rest_calls.clone();
                move |headers: HeaderMap, Json(body): Json<Value>| {
                    let calls = calls.clone();
                    async move {
                        assert_eq!(headers["authorization"], "Bearer KGAT_fixture");
                        assert_eq!(body["datasetDataSources"], json!(["alice/input"]));
                        assert_eq!(body["text"], "approved source");
                        assert_eq!(body["id"], 10);
                        calls.lock().unwrap().push(body.clone());
                        let execution = body["kernelExecutionType"].as_str().unwrap_or_default();
                        if execution == "QUICK_SAVE" {
                            (StatusCode::OK, Json(json!({
                                "kernelId": 10, "versionNumber": 6, "invalidDatasetSources": []
                            })))
                        } else {
                            assert_eq!(execution, "SAVE_AND_RUN_ALL");
                            if body["enableGpu"] == true {
                                (StatusCode::BAD_GATEWAY, Json(json!({"error": "upstream"})))
                            } else {
                                (StatusCode::OK, Json(json!({
                                    "versionNumber": 7, "invalidDatasetSources": []
                                })))
                            }
                        }
                    }
                }
            }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = KaggleClient::new(&format!("http://{addr}/mcp")).unwrap();
        let creds = KaggleCredentials {
            username: String::new(),
            key: "KGAT_fixture".into(),
        };

        assert_eq!(client.verify_identity(&creds).await.unwrap(), "alice");
        assert_eq!(
            client
                .list_owned_notebooks(&creds, 1, 20, "")
                .await
                .unwrap()
                .len(),
            2
        );
        let found = client
            .search_datasets(&creds, "My", "input", 1)
            .await
            .unwrap();
        assert_eq!(found[0]["version"], 2);
        assert_eq!(found[0]["total_bytes"], 486513);
        let detail = client
            .inspect_notebook_version(&creds, "alice/train-one", Some("v7"))
            .await
            .unwrap();
        assert_eq!(detail["status"], "COMPLETE");
        assert_eq!(
            detail["files"],
            json!([{"fileName":"metrics.json","url":"https://example.test/private"}])
        );

        let attached = vec!["alice/input".to_string()];
        let submit = |accel| {
            client.push_notebook(
                &creds,
                "alice/train-one",
                "push",
                accel,
                Some(&attached),
                "approved source".into(),
            )
        };
        assert!(
            matches!(submit("cpu").await, KaggleSubmitOutcome::Accepted { external_id, .. } if external_id == "v7")
        );
        assert_eq!(submit("gpu").await, KaggleSubmitOutcome::Ambiguous);

        let calls = rest_calls.lock().unwrap();
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[0]["kernelExecutionType"], "QUICK_SAVE");
        assert_eq!(calls[1]["kernelExecutionType"], "SAVE_AND_RUN_ALL");
        assert_eq!(calls[2]["kernelExecutionType"], "QUICK_SAVE");
        assert_eq!(calls[3]["kernelExecutionType"], "SAVE_AND_RUN_ALL");
    }

    #[test]
    fn notebook_sources_require_github_paths_and_immutable_revisions() {
        let revision = "a".repeat(40);
        assert_eq!(
            source_url("org/repo", "src/test.ipynb", &revision)
                .unwrap()
                .host_str(),
            Some("raw.githubusercontent.com")
        );
        assert!(source_url("org/repo", "../test.ipynb", &revision).is_err());
        assert!(source_url("org/repo", "test.ipynb", "main").is_err());
        assert!(source_url("org/repo", "%2f/test.ipynb", &revision).is_err());
    }

    #[test]
    fn tokens_are_bound_to_the_owner_and_connection() {
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[5; 32]).unwrap());
        let encrypted = seal(&key, "user-a", "connection-1", "test-credential").unwrap();
        assert_eq!(
            unseal(&key, "user-a", "connection-1", encrypted.clone()).unwrap(),
            "test-credential"
        );
        assert!(unseal(&key, "user-b", "connection-1", encrypted.clone()).is_err());
        assert!(unseal(&key, "user-a", "connection-2", encrypted).is_err());
    }

    #[test]
    fn notebook_identifiers_are_exact() {
        assert!(valid_notebook("school-team/model_1"));
        for invalid in [
            "team/",
            "/script",
            "../script",
            "org/dir/script",
            "org/Script",
        ] {
            assert!(!valid_notebook(invalid));
        }
    }

    #[test]
    fn parse_session_output_formats_json_logs_and_keeps_https_urls() {
        let body = json!({
            "files": [
                { "file_name": "submission.csv", "url": "https://www.kaggleusercontent.com/kf/1/submission.csv" },
                { "file_name": "unsafe.txt", "url": "javascript:alert(1)" }
            ],
            "log": "[{\"stream_name\":\"stderr\",\"time\":3.05,\"data\":\"Start\\n\"},{\"stream_name\":\"stdout\",\"time\":12.4,\"data\":\"Epoch 1: 0.91\\n\"}]"
        });
        let (files, log) = parse_session_output(&body);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["fileName"], "submission.csv");
        assert_eq!(files[0]["url"], "https://www.kaggleusercontent.com/kf/1/submission.csv");
        assert_eq!(files[1]["fileName"], "unsafe.txt");
        assert!(files[1].get("url").is_none());
        assert!(log.contains("[   3.0s] Start") || log.contains("[   3.1s] Start"));
        assert!(log.contains("[  12.4s] Epoch 1: 0.91"));
    }
}
