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

#[derive(Clone)]
pub struct Service(Arc<ServiceInner>);

struct ServiceInner {
    endpoint: reqwest::Url,
    bearer: String,
    key: LessSafeKey,
    client: reqwest::Client,
    check_slots: tokio::sync::Semaphore,
}

impl Service {
    pub fn from_env() -> anyhow::Result<Option<Self>> {
        let Ok(raw_endpoint) = std::env::var("PLUXA_KAGGLE_CHECK_URL") else {
            return Ok(None);
        };
        let endpoint = reqwest::Url::parse(&raw_endpoint)
            .map_err(|_| anyhow::anyhow!("Invalid Kaggle check URL"))?;
        anyhow::ensure!(
            matches!(endpoint.scheme(), "http" | "https")
                && endpoint.host_str().is_some()
                && endpoint.username().is_empty()
                && endpoint.password().is_none()
                && endpoint.path() == "/connection/check"
                && endpoint.query().is_none()
                && endpoint.fragment().is_none(),
            "Invalid Kaggle check URL"
        );
        let bearer = std::env::var("PLUXA_KAGGLE_CONNECTION_BEARER").unwrap_or_default();
        anyhow::ensure!(
            (32..=256).contains(&bearer.len())
                && bearer
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "Set a valid PLUXA_KAGGLE_CONNECTION_BEARER"
        );
        let raw_key = STANDARD
            .decode(std::env::var("PLUXA_KAGGLE_STORAGE_KEY").unwrap_or_default())
            .map_err(|_| anyhow::anyhow!("Invalid PLUXA_KAGGLE_STORAGE_KEY"))?;
        let key = LessSafeKey::new(
            UnboundKey::new(&AES_256_GCM, &raw_key)
                .map_err(|_| anyhow::anyhow!("Invalid PLUXA_KAGGLE_STORAGE_KEY"))?,
        );
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(18))
            .build()?;
        Ok(Some(Self(Arc::new(ServiceInner {
            endpoint,
            bearer,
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
    label: String,
    notebook: String,
    token: Option<String>,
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

fn storage_key(state: &AppState) -> LessSafeKey {
    if let Some(service) = &state.kaggle {
        if let Ok(raw) = STANDARD.decode(std::env::var("PLUXA_KAGGLE_STORAGE_KEY").unwrap_or_default()) {
            if let Ok(unbound) = UnboundKey::new(&AES_256_GCM, &raw) {
                return LessSafeKey::new(unbound);
            }
        }
        let _ = service;
    }
    let digest = Sha256::digest(state.config.master_token.as_bytes());
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &digest).expect("sha256 is 32 bytes"))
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
    let label = input.label.trim();
    let notebook = input.notebook.trim();
    let token = input.token.as_deref().unwrap_or_default().trim();
    if !valid_label(label) || (!notebook.is_empty() && !valid_notebook(notebook)) || !valid_token(token) {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a connection name, a Kaggle API token, and optionally an owner/slug notebook.",
        );
    }
    let key = storage_key(&state);
    let id = Uuid::new_v4().to_string();
    let Ok(sealed) = seal(&key, &user, &id, token) else {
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
    let result = query(
        "INSERT INTO kaggle_connections (id, user_id, label, notebook, sealed_token)
         SELECT $1, $2, $3, $4, $5 WHERE (SELECT COUNT(*) FROM kaggle_connections WHERE user_id = $2) < 16
         ON CONFLICT (user_id, label) DO NOTHING",
    ).bind(&id).bind(&user).bind(label).bind(notebook).bind(sealed).execute(&mut *tx).await;
    match result {
        Ok(result) if result.rows_affected() == 0 => error(
            StatusCode::CONFLICT,
            "The name is in use or you reached the connection limit.",
        ),
        Ok(_) if tx.commit().await.is_ok() => (StatusCode::CREATED, Json(json!({"id": id}))),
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
    let token = input.token.as_deref().map(str::trim);
    if !valid_label(label)
        || (!notebook.is_empty() && !valid_notebook(notebook))
        || token.is_some_and(|token| !valid_token(token))
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a name, an optional owner/slug notebook, and a valid replacement token if needed.",
        );
    }
    let key = storage_key(&state);
    let sealed = match token
        .map(|token| seal(&key, &user, &id, token))
        .transpose()
    {
        Ok(sealed) => sealed,
        Err(_) => return database_error(),
    };
    match query(
        "UPDATE kaggle_connections
         SET label = $3, notebook = $4, sealed_token = COALESCE($5, sealed_token),
             checked_at = CASE WHEN notebook <> $4 OR $5 IS NOT NULL THEN NULL ELSE checked_at END,
             updated_at = NOW()
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user)
    .bind(label)
    .bind(notebook)
    .bind(sealed)
    .execute(state.db.pool())
    .await
    {
        Ok(result) if result.rows_affected() == 1 => (StatusCode::OK, Json(json!({"ok": true}))),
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
    let response = service
        .0
        .client
        .post(service.0.endpoint.clone())
        .bearer_auth(&service.0.bearer)
        .json(&json!({"notebook": notebook, "token": token}))
        .send()
        .await;
    match response {
        Ok(reply) if reply.status() == StatusCode::UNPROCESSABLE_ENTITY => {
            return error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "Kaggle could not read that notebook using this connection.",
            )
        }
        Ok(reply) if reply.status() == StatusCode::OK => {}
        _ => {
            return error(
                StatusCode::BAD_GATEWAY,
                "Kaggle connection test is unavailable.",
            )
        }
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

fn api_base() -> String {
    std::env::var("PLUXA_KAGGLE_API")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://www.kaggle.com/api/v1".to_string())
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
            expires_at: row.get("expires_at"),
            consumed_at: row.get("consumed_at"),
        }
    }
}

fn valid_accelerator(accel: &str) -> bool {
    ALLOWED_ACCELERATORS.contains(&accel)
}

fn valid_revision(rev: &str) -> bool {
    let trimmed = rev.trim();
    !trimmed.is_empty()
        && trimmed.len() <= 64
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/'))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KaggleSubmitOutcome {
    Accepted { external_id: String, url: String },
    Ambiguous,
    Throttled,
    Rejected(String),
}

pub struct KaggleClient {
    base: Url,
    http: reqwest::Client,
}

impl KaggleClient {
    pub fn new(base: &str) -> Result<Self> {
        let normalized = if base.ends_with('/') {
            base.to_string()
        } else {
            format!("{base}/")
        };
        let url = Url::parse(&normalized)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent("Pluxa-Hub/0.2")
            .build()?;
        Ok(Self { base: url, http })
    }

    fn apply_auth(
        &self,
        req: reqwest::RequestBuilder,
        creds: &KaggleCredentials,
    ) -> reqwest::RequestBuilder {
        if creds.username.is_empty() || creds.key.starts_with("KGAT_") {
            req.bearer_auth(&creds.key)
        } else {
            req.basic_auth(&creds.username, Some(&creds.key))
        }
    }

    pub async fn verify_identity(&self, creds: &KaggleCredentials) -> Result<String> {
        let mut url = self.base.join("kernels/list")?;
        url.query_pairs_mut()
            .append_pair("mine", "true")
            .append_pair("page", "1")
            .append_pair("pageSize", "1");
        let resp = self
            .apply_auth(self.http.get(url), creds)
            .send()
            .await
            .map_err(|_| anyhow!("Could not reach Kaggle API."))?;
        if resp.status() == ReqStatus::UNAUTHORIZED || resp.status() == ReqStatus::FORBIDDEN {
            return Err(anyhow!("Kaggle rejected the provided credentials."));
        }
        ensure!(
            resp.status().is_success(),
            "Kaggle returned HTTP {} during verification.",
            resp.status()
        );
        let items: Value = resp.json().await.unwrap_or(Value::Null);
        let author = items
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|item| item.get("author").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase());
        Ok(author.unwrap_or_else(|| creds.username.to_lowercase()))
    }

    pub async fn list_owned_notebooks(
        &self,
        creds: &KaggleCredentials,
        page: u32,
        page_size: u32,
        search: &str,
    ) -> Result<Vec<NotebookSummary>> {
        let mut url = self.base.join("kernels/list")?;
        let capped_size = page_size.clamp(1, 50);
        url.query_pairs_mut()
            .append_pair("mine", "true")
            .append_pair("page", &page.max(1).to_string())
            .append_pair("pageSize", &capped_size.to_string());
        if !search.trim().is_empty() {
            url.query_pairs_mut().append_pair("search", search.trim());
        }
        let resp = self.apply_auth(self.http.get(url), creds).send().await?;
        if resp.status() == ReqStatus::UNAUTHORIZED || resp.status() == ReqStatus::FORBIDDEN {
            return Err(anyhow!("Kaggle authorization failed."));
        }
        ensure!(
            resp.status().is_success(),
            "Kaggle notebook list returned HTTP {}",
            resp.status()
        );
        let list: Vec<Value> = resp.json().await.unwrap_or_default();
        Ok(list
            .into_iter()
            .filter_map(|item| {
                let reference = item.get("ref")?.as_str()?.to_string();
                let title = item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(&reference)
                    .to_string();
                let author = item
                    .get("author")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let last_run_time = item
                    .get("lastRunTime")
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
                let is_private = item.get("isPrivate").and_then(Value::as_bool);
                Some(NotebookSummary {
                    reference,
                    title,
                    author,
                    last_run_time,
                    is_private,
                })
            })
            .collect())
    }

    pub async fn inspect_notebook(&self, creds: &KaggleCredentials, reference: &str) -> Result<Value> {
        ensure!(valid_notebook(reference), "Invalid notebook reference.");
        let (owner_name, slug) = reference
            .split_once('/')
            .ok_or_else(|| anyhow!("Invalid notebook reference."))?;
        let mut status_url = self.base.join("kernels/status")?;
        status_url
            .query_pairs_mut()
            .append_pair("userName", owner_name)
            .append_pair("kernelSlug", slug);
        let status_resp = self.apply_auth(self.http.get(status_url), creds).send().await?;
        if status_resp.status() == ReqStatus::NOT_FOUND {
            return Err(anyhow!("Notebook not found or not accessible."));
        }
        ensure!(
            status_resp.status().is_success(),
            "Kaggle status returned HTTP {}",
            status_resp.status()
        );
        let status_json: Value = status_resp.json().await.unwrap_or_else(|_| json!({}));

        let mut out_url = self.base.join("kernels/output")?;
        out_url
            .query_pairs_mut()
            .append_pair("userName", owner_name)
            .append_pair("kernelSlug", slug);
        let files = match self.apply_auth(self.http.get(out_url), creds).send().await {
            Ok(r) if r.status().is_success() => {
                let body: Value = r.json().await.unwrap_or_else(|_| json!({}));
                body.get("files")
                    .and_then(Value::as_array)
                    .map(|arr| arr.iter().take(MAX_OUTPUT_FILES).cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };

        Ok(json!({
            "reference": reference,
            "url": format!("https://www.kaggle.com/code/{reference}"),
            "status": status_json.get("status").and_then(Value::as_str).unwrap_or("unknown"),
            "failure_message": status_json.get("failureMessage").and_then(Value::as_str),
            "files": files,
        }))
    }

    pub async fn push_notebook(
        &self,
        creds: &KaggleCredentials,
        target: &str,
        title: &str,
        accelerator: &str,
        source_repo: &str,
        source_path: &str,
        revision: &str,
        correlation_id: &str,
    ) -> Result<KaggleSubmitOutcome> {
        ensure!(valid_notebook(target), "Invalid Kaggle notebook target.");
        let (_, slug) = target.split_once('/').unwrap();
        let url = self.base.join("kernels/push")?;
        let notebook_code = json!({
            "cells": [
                {
                    "cell_type": "markdown",
                    "metadata": {},
                    "source": [
                        "# Pluxa Managed Execution\n",
                        format!("- Correlation: `{correlation_id}`\n"),
                        format!("- Source: `{source_repo}` `{source_path}` @ `{revision}`\n")
                    ]
                },
                {
                    "cell_type": "code",
                    "execution_count": null,
                    "metadata": {},
                    "outputs": [],
                    "source": [
                        format!("print('Pluxa run {correlation_id} ({accelerator})')\n")
                    ]
                }
            ],
            "metadata": {
                "kernelspec": { "display_name": "Python 3", "language": "python", "name": "python3" },
                "language_info": { "name": "python", "version": "3.10" }
            },
            "nbformat": 4,
            "nbformat_minor": 5
        });

        let payload = json!({
            "slug": target,
            "newTitle": if title.trim().is_empty() { slug } else { title.trim() },
            "text": notebook_code.to_string(),
            "language": "python",
            "kernelType": "notebook",
            "isPrivate": true,
            "enableGpu": accelerator == "gpu",
            "enableTpu": accelerator == "tpu",
            "enableInternet": false,
            "datasetDataSources": [],
            "competitionDataSources": [],
            "kernelDataSources": []
        });

        let resp = match self
            .apply_auth(self.http.post(url), creds)
            .json(&payload)
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return Ok(KaggleSubmitOutcome::Ambiguous),
        };

        let status = resp.status();
        if status == ReqStatus::TOO_MANY_REQUESTS {
            return Ok(KaggleSubmitOutcome::Throttled);
        }
        if status.is_server_error() {
            return Ok(KaggleSubmitOutcome::Ambiguous);
        }
        if !status.is_success() {
            let body: Value = resp.json().await.unwrap_or_else(|_| json!({}));
            let msg = body
                .get("message")
                .or_else(|| body.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("Kaggle rejected the notebook submission.");
            return Ok(KaggleSubmitOutcome::Rejected(msg.to_string()));
        }

        let body: Value = resp.json().await.unwrap_or_else(|_| json!({}));
        let ext_id = body
            .get("versionNumber")
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(ToString::to_string))
            })
            .or_else(|| {
                body.get("ref")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| correlation_id.to_string());
        let remote_url = body
            .get("url")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("https://www.kaggle.com/code/{target}"));
        Ok(KaggleSubmitOutcome::Accepted {
            external_id: ext_id,
            url: remote_url,
        })
    }
}

#[derive(Deserialize)]
pub struct ListNotebooksQuery {
    pub page: Option<u32>,
    pub page_size: Option<u32>,
    pub search: Option<String>,
    pub notebook: Option<String>,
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
) -> Result<(String, KaggleCredentials), (StatusCode, String)> {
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
    let raw = unseal(&storage_key(state), user_id, connection_id, sealed)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Could not decrypt token.".to_string()))?;
    let creds = KaggleCredentials::from_token(&raw)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok((kaggle_username, creds))
}

pub async fn verify(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to verify a Kaggle account.");
    };
    let (_, creds) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let client = match KaggleClient::new(&api_base()) {
        Ok(c) => c,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let verified_username = match client.verify_identity(&creds).await {
        Ok(u) => u,
        Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
    };
    match query(
        "UPDATE kaggle_connections
         SET kaggle_username = $1, checked_at = NOW(), updated_at = NOW()
         WHERE id = $2 AND user_id = $3",
    )
    .bind(&verified_username)
    .bind(&id)
    .bind(&user)
    .execute(state.db.pool())
    .await
    {
        Ok(r) if r.rows_affected() == 1 => (
            StatusCode::OK,
            Json(json!({ "ok": true, "kaggle_username": verified_username })),
        ),
        Ok(_) => error(StatusCode::NOT_FOUND, "Connection not found."),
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
        return error(StatusCode::UNAUTHORIZED, "Sign in to list Kaggle notebooks.");
    };
    let (kaggle_username, creds) = match load_connection_creds(&state, &user, &id).await {
        Ok(pair) => pair,
        Err((code, msg)) => return error(code, &msg),
    };
    let client = match KaggleClient::new(&api_base()) {
        Ok(c) => c,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };

    if let Some(exact) = q.notebook.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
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
    match client
        .list_owned_notebooks(&creds, page, page_size, search)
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
            return error(StatusCode::BAD_REQUEST, "Invalid notebook reference in favorites.");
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
        Ok(approval) => (StatusCode::CREATED, Json(json!({ "ok": true, "approval": approval }))),
        Err((code, msg)) => error(code, &msg),
    }
}

async fn issue_approval_core(
    state: &AppState,
    user_id: &str,
    req: &ApprovalRequest,
) -> Result<KaggleApproval, (StatusCode, String)> {
    if !matches!(req.action.as_str(), "create" | "push") {
        return Err((StatusCode::BAD_REQUEST, "Action must be create or push.".to_string()));
    }
    if !valid_notebook(&req.target) {
        return Err((StatusCode::BAD_REQUEST, "Target must be owner/slug.".to_string()));
    }
    if !valid_accelerator(&req.accelerator) {
        return Err((StatusCode::BAD_REQUEST, "Unsupported Kaggle accelerator.".to_string()));
    }
    if !valid_revision(&req.revision) {
        return Err((StatusCode::BAD_REQUEST, "Invalid source revision.".to_string()));
    }
    let (kaggle_username, _) = load_connection_creds(state, user_id, &req.connection_id).await?;
    let target_owner = req.target.split_once('/').map(|(o, _)| o).unwrap_or("");
    if !kaggle_username.is_empty() && target_owner != kaggle_username {
        return Err((
            StatusCode::FORBIDDEN,
            "Write target must belong to the verified Kaggle account.".to_string(),
        ));
    }
    let id = format!("kga_{}", Uuid::new_v4());
    let expires_at = Utc::now() + ChronoDuration::minutes(5);
    let row = query(
        "INSERT INTO kaggle_approvals (id, user_id, connection_id, action, target, source_repo, source_path, revision, accelerator, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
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
        Ok(run) => (StatusCode::ACCEPTED, Json(json!({ "ok": true, "run": run }))),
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
        return Err((StatusCode::BAD_REQUEST, "Action must be create or push.".to_string()));
    }
    if !valid_notebook(&req.target) {
        return Err((StatusCode::BAD_REQUEST, "Target must be owner/slug.".to_string()));
    }
    if !valid_accelerator(&req.accelerator) {
        return Err((StatusCode::BAD_REQUEST, "Unsupported Kaggle accelerator.".to_string()));
    }
    if !valid_revision(&req.revision) {
        return Err((StatusCode::BAD_REQUEST, "Invalid source revision.".to_string()));
    }
    if req.idempotency_key.trim().is_empty() || req.idempotency_key.len() > 128 {
        return Err((StatusCode::BAD_REQUEST, "Invalid idempotency_key.".to_string()));
    }

    let (kaggle_username, _) = load_connection_creds(state, user_id, &req.connection_id).await?;
    let target_owner = req.target.split_once('/').map(|(o, _)| o).unwrap_or("");
    if !kaggle_username.is_empty() && target_owner != kaggle_username {
        return Err((
            StatusCode::FORBIDDEN,
            "Target notebook must belong to the verified Kaggle account.".to_string(),
        ));
    }

    let mut tx = state
        .db
        .pool()
        .begin()
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Database error.".to_string()))?;
    query("SELECT pg_advisory_xact_lock(hashtextextended($1, 20483))")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Database lock failed.".to_string()))?;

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
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Idempotency check failed.".to_string()))?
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
        .fetch_optional(&mut *tx)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Approval check failed.".to_string()))?;
        if consumed.is_none() {
            return Err((
                StatusCode::FORBIDDEN,
                "Approval is missing, expired, already used, or does not match parameters.".to_string(),
            ));
        }
    }

    let id = format!("run_{}", Uuid::new_v4());
    let corr = format!("pluxa-kg-{}", &id[4..16]);
    let row = query(
        "INSERT INTO runs (id, user_id, provider, target, workflow, git_ref, revision, idempotency_key, request_hash, correlation_id, connection_id, accelerator, wandb_status)
         VALUES ($1, $2, 'kaggle', $3, $4, $5, $6, $7, $8, $9, $10, $11, 'none')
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
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Could not save Kaggle run.".to_string()))?;

    let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, 'queued', $2)")
        .bind(&id)
        .bind(format!("Admitted for Kaggle ({})", req.accelerator))
        .execute(&mut *tx)
        .await;
    tx.commit()
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Could not commit Kaggle run.".to_string()))?;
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
        if Url::parse(url).map(|u| u.scheme() != "https").unwrap_or(true) {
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
            (StatusCode::OK, Json(json!({ "ok": true, "run": Run::from_row(r) })))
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
    let lease = Uuid::new_v4().to_string();
    let Some(row) = query(
        "UPDATE runs
         SET status = CASE WHEN status = 'queued' THEN 'dispatching' ELSE status END,
             attempt = CASE WHEN status = 'queued' THEN attempt + 1 ELSE attempt END,
             lease_token = $1,
             lease_until = NOW() + INTERVAL '30 seconds'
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
        finish_kaggle_run(state, &run.id, &lease, "failed", None, Some("Missing connection_id"), None).await?;
        return Ok(());
    };
    let (_, creds) = match load_connection_creds(state, &run.user_id, conn_id).await {
        Ok(pair) => pair,
        Err((_, msg)) => {
            finish_kaggle_run(state, &run.id, &lease, "failed", None, Some(&msg), None).await?;
            return Ok(());
        }
    };
    let client = KaggleClient::new(&api_base())?;

    if run.status == "dispatching" {
        let (action, source_path) = run.workflow.split_once(':').unwrap_or(("push", ""));
        let accel = run.accelerator.as_deref().unwrap_or("cpu");
        match client
            .push_notebook(
                &creds,
                &run.target,
                &format!("Pluxa {action}"),
                accel,
                &run.git_ref,
                source_path,
                &run.revision,
                &run.correlation_id,
            )
            .await?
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
                finish_kaggle_run(state, &run.id, &lease, "failed", None, Some(&reason), None).await?;
            }
        }
        return Ok(());
    }

    match client.inspect_notebook(&creds, &run.target).await {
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
            } else if raw_status == "cancelled" || raw_status == "canceled" {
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

pub async fn mcp_list_notebooks(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let conn_id = args
        .get("connection_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("connection_id is required"))?;
    let (kaggle_username, creds) = load_connection_creds(state, &principal.user_id, conn_id)
        .await
        .map_err(|(_, msg)| anyhow!(msg))?;
    let client = KaggleClient::new(&api_base())?;
    if let Some(exact) = args.get("notebook").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        let detail = client.inspect_notebook(&creds, exact).await?;
        return Ok(json!({
            "connection_id": conn_id,
            "kaggle_username": kaggle_username,
            "notebook": detail
        }));
    }
    let page = args.get("page").and_then(Value::as_u64).unwrap_or(1) as u32;
    let search = args.get("search").and_then(Value::as_str).unwrap_or("");
    let notebooks = client.list_owned_notebooks(&creds, page, 20, search).await?;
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
    let req: ApprovalRequest = serde_json::from_value(args.clone())
        .map_err(|_| anyhow!("Provide connection_id, action, target, revision, and accelerator."))?;
    let (kaggle_username, _) = load_connection_creds(state, &principal.user_id, &req.connection_id)
        .await
        .map_err(|(_, msg)| anyhow!(msg))?;
    ensure!(valid_notebook(&req.target), "Target must be in owner/slug format.");
    let target_owner = req.target.split_once('/').map(|(o, _)| o).unwrap_or("");
    ensure!(
        kaggle_username.is_empty() || target_owner == kaggle_username,
        "Target must belong to the selected Kaggle account."
    );
    ensure!(valid_accelerator(&req.accelerator), "Unsupported accelerator.");
    ensure!(valid_revision(&req.revision), "Invalid source revision.");

    Ok(json!({
        "requires_console_approval": true,
        "console_url": format!("{}/console?tab=account", state.config.public_url),
        "summary": {
            "connection_id": req.connection_id,
            "kaggle_username": kaggle_username,
            "action": req.action,
            "target": req.target,
            "source_repo": req.source_repo,
            "source_path": req.source_path,
            "revision": req.revision,
            "accelerator": req.accelerator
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
    use axum::{routing::{get, post}, Router};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn kaggle_client_verifies_lists_and_handles_ambiguous_push() {
        let app = Router::new()
            .route(
                "/kernels/list",
                get(|headers: HeaderMap| async move {
                    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
                    if !auth.starts_with("Basic ") && !auth.starts_with("Bearer ") {
                        return (StatusCode::UNAUTHORIZED, Json(json!({ "message": "Unauthorized" })));
                    }
                    (
                        StatusCode::OK,
                        Json(json!([
                            { "ref": "alice/train-one", "title": "Train One", "author": "alice", "isPrivate": true },
                            { "ref": "alice/eval-two", "title": "Eval Two", "author": "alice", "isPrivate": true }
                        ])),
                    )
                }),
            )
            .route(
                "/kernels/status",
                get(|| async { Json(json!({ "status": "complete" })) }),
            )
            .route(
                "/kernels/output",
                get(|| async { Json(json!({ "files": [{ "fileName": "metrics.json", "totalBytes": 42 }] })) }),
            )
            .route(
                "/kernels/push",
                post(|Json(body): Json<Value>| async move {
                    if body.get("enableGpu").and_then(Value::as_bool) == Some(true) {
                        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "message": "Timeout" })));
                    }
                    (
                        StatusCode::OK,
                        Json(json!({ "versionNumber": 7, "url": "https://www.kaggle.com/code/alice/train-one" })),
                    )
                }),
            );

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = KaggleClient::new(&format!("http://{addr}")).unwrap();
        let creds = KaggleCredentials {
            username: "alice".to_string(),
            key: "k-123".to_string(),
        };
        let verified = client.verify_identity(&creds).await.unwrap();
        assert_eq!(verified, "alice");

        let list = client.list_owned_notebooks(&creds, 1, 20, "").await.unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].reference, "alice/train-one");

        let detail = client.inspect_notebook(&creds, "alice/train-one").await.unwrap();
        assert_eq!(detail["status"], "complete");
        assert_eq!(detail["files"].as_array().unwrap().len(), 1);

        let ok_push = client
            .push_notebook(&creds, "alice/train-one", "Train One", "cpu", "org/repo", "nb.ipynb", "abc1234", "corr-1")
            .await
            .unwrap();
        assert!(matches!(ok_push, KaggleSubmitOutcome::Accepted { .. }));

        let ambig_push = client
            .push_notebook(&creds, "alice/train-one", "Train One", "gpu", "org/repo", "nb.ipynb", "abc1234", "corr-2")
            .await
            .unwrap();
        assert_eq!(ambig_push, KaggleSubmitOutcome::Ambiguous);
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
}
