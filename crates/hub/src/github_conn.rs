use crate::{
    auth::{self, AuthPrincipal},
    AppState,
};
use anyhow::{anyhow, ensure, Result};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use rand_core::{OsRng, RngCore};
use reqwest::StatusCode as ReqStatus;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx_core::{query::query, row::Row};
use std::time::Duration;
use url::Url;
use uuid::Uuid;

type Response = (StatusCode, Json<Value>);

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "ok": false, "error": message })))
}

async fn principal(state: &AppState, headers: &HeaderMap) -> Option<AuthPrincipal> {
    auth::resolve_principal(headers, &state.db, &state.config.master_token).await
}

fn api_base() -> String {
    std::env::var("PLUXA_GITHUB_API")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://api.github.com".to_string())
}

fn storage_key(state: &AppState) -> LessSafeKey {
    if let Ok(raw) = STANDARD.decode(std::env::var("PLUXA_KAGGLE_STORAGE_KEY").unwrap_or_default()) {
        if let Ok(unbound) = UnboundKey::new(&AES_256_GCM, &raw) {
            return LessSafeKey::new(unbound);
        }
    }
    let digest = Sha256::digest(state.config.master_token.as_bytes());
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &digest).expect("sha256 is 32 bytes"))
}

fn aad(owner: &str, id: &str) -> String {
    format!("pluxa-github-v1:{owner}:{id}")
}

fn seal(key: &LessSafeKey, owner: &str, id: &str, token: &str) -> Result<Vec<u8>> {
    let mut nonce = [0u8; 12];
    OsRng.try_fill_bytes(&mut nonce)?;
    let mut bytes = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(aad(owner, id).as_bytes()),
        &mut bytes,
    )
    .map_err(|_| anyhow!("Could not encrypt GitHub token"))?;
    Ok([nonce.as_slice(), bytes.as_slice()].concat())
}

fn unseal(key: &LessSafeKey, owner: &str, id: &str, mut bytes: Vec<u8>) -> Result<String> {
    let (nonce, ciphertext) = bytes
        .split_at_mut_checked(12)
        .ok_or_else(|| anyhow!("Invalid encrypted GitHub token"))?;
    let nonce = Nonce::try_assume_unique_for_key(nonce)
        .map_err(|_| anyhow!("Invalid token nonce"))?;
    let token = key
        .open_in_place(nonce, Aad::from(aad(owner, id).as_bytes()), ciphertext)
        .map_err(|_| anyhow!("Could not decrypt GitHub token"))?;
    Ok(String::from_utf8(token.to_vec())?)
}

fn valid_repo(repo: &str) -> Option<(&str, &str)> {
    let (owner, name) = repo.trim().split_once('/')?;
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    (ok(owner) && ok(name)).then_some((owner, name))
}

#[derive(Debug, Clone, Serialize)]
pub struct RepoSummary {
    pub full_name: String,
    pub private: bool,
    pub default_branch: String,
    pub html_url: String,
}

pub struct GitHubClient {
    base: Url,
    http: reqwest::Client,
}

impl GitHubClient {
    pub fn new(base: &str) -> Result<Self> {
        let normalized = if base.ends_with('/') {
            base.to_string()
        } else {
            format!("{base}/")
        };
        let url = Url::parse(&normalized)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("Pluxa-Hub/0.2")
            .build()?;
        Ok(Self { base: url, http })
    }

    pub async fn verify_user(&self, token: &str) -> Result<String> {
        let url = self.base.join("user")?;
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|_| anyhow!("Could not reach GitHub API."))?;
        if resp.status() == ReqStatus::UNAUTHORIZED || resp.status() == ReqStatus::FORBIDDEN {
            return Err(anyhow!("GitHub rejected the provided token."));
        }
        ensure!(
            resp.status().is_success(),
            "GitHub returned HTTP {} during verification.",
            resp.status()
        );
        let body: Value = resp.json().await?;
        let login = body
            .get("login")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("GitHub did not return a user login."))?;
        Ok(login.to_string())
    }

    pub async fn list_repos(
        &self,
        token: &str,
        page: u32,
        search: &str,
    ) -> Result<Vec<RepoSummary>> {
        let mut url = self.base.join("user/repos")?;
        url.query_pairs_mut()
            .append_pair("sort", "updated")
            .append_pair("per_page", "30")
            .append_pair("page", &page.max(1).to_string());
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "GitHub repo list returned HTTP {}.",
            resp.status()
        );
        let items: Vec<Value> = resp.json().await.unwrap_or_default();
        let needle = search.trim().to_lowercase();
        Ok(items
            .into_iter()
            .filter_map(|item| {
                let full_name = item.get("full_name")?.as_str()?.to_string();
                if !needle.is_empty() && !full_name.to_lowercase().contains(&needle) {
                    return None;
                }
                Some(RepoSummary {
                    full_name,
                    private: item.get("private").and_then(Value::as_bool).unwrap_or(false),
                    default_branch: item
                        .get("default_branch")
                        .and_then(Value::as_str)
                        .unwrap_or("main")
                        .to_string(),
                    html_url: item
                        .get("html_url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect())
    }

    pub async fn resolve_ref(&self, token: &str, repo: &str, git_ref: &str) -> Result<Value> {
        let (owner, name) = valid_repo(repo).ok_or_else(|| anyhow!("Invalid owner/repo."))?;
        let clean_ref = git_ref.trim();
        ensure!(
            !clean_ref.is_empty()
                && clean_ref.len() <= 128
                && clean_ref
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/')),
            "Invalid git ref."
        );
        let mut url = self
            .base
            .join(&format!("repos/{owner}/{name}/commits"))?;
        url.path_segments_mut()
            .map_err(|_| anyhow!("Invalid URL"))?
            .push(clean_ref);
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "GitHub ref lookup returned HTTP {}.",
            resp.status()
        );
        let body: Value = resp.json().await?;
        let sha = body
            .get("sha")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing commit SHA."))?;
        let message = body
            .get("commit")
            .and_then(|c| c.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("");
        Ok(json!({
            "repo": format!("{owner}/{name}"),
            "ref": clean_ref,
            "sha": sha,
            "message": message,
        }))
    }

    pub async fn list_branches(&self, token: &str, repo: &str) -> Result<Vec<Value>> {
        let (owner, name) = valid_repo(repo).ok_or_else(|| anyhow!("Invalid owner/repo."))?;
        let mut url = self
            .base
            .join(&format!("repos/{owner}/{name}/branches"))?;
        url.query_pairs_mut().append_pair("per_page", "100");
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "GitHub branches lookup returned HTTP {}.",
            resp.status()
        );
        let items: Vec<Value> = resp.json().await.unwrap_or_default();
        Ok(items
            .into_iter()
            .filter_map(|item| {
                let branch_name = item.get("name")?.as_str()?.trim().to_string();
                if branch_name.is_empty() {
                    return None;
                }
                let sha = item
                    .get("commit")
                    .and_then(|c| c.get("sha"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                Some(json!({ "name": branch_name, "sha": sha }))
            })
            .collect())
    }

    pub async fn list_notebooks(
        &self,
        token: &str,
        repo: &str,
        git_ref: &str,
    ) -> Result<Vec<String>> {
        let (owner, name) = valid_repo(repo).ok_or_else(|| anyhow!("Invalid owner/repo."))?;
        let clean_ref = git_ref.trim();
        ensure!(
            !clean_ref.is_empty()
                && clean_ref.len() <= 128
                && clean_ref
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/')),
            "Invalid git ref."
        );
        let mut url = self
            .base
            .join(&format!("repos/{owner}/{name}/git/trees/"))?;
        url.path_segments_mut()
            .map_err(|_| anyhow!("Invalid URL"))?
            .pop_if_empty()
            .push(clean_ref);
        url.query_pairs_mut().append_pair("recursive", "1");
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "GitHub tree lookup returned HTTP {}.",
            resp.status()
        );
        let body: Value = resp.json().await?;
        let mut paths: Vec<String> = body
            .get("tree")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                if entry.get("type").and_then(Value::as_str) != Some("blob") {
                    return None;
                }
                let path = entry.get("path")?.as_str()?.trim();
                if !path.ends_with(".ipynb") || path.contains(".ipynb_checkpoints/") {
                    return None;
                }
                Some(path.to_string())
            })
            .collect();
        paths.sort();
        paths.truncate(200);
        Ok(paths)
    }

    pub async fn fetch_raw_file(
        &self,
        token: &str,
        repo: &str,
        path: &str,
        git_ref: &str,
    ) -> Result<Vec<u8>> {
        let (owner, name) = valid_repo(repo).ok_or_else(|| anyhow!("Invalid owner/repo."))?;
        let clean_ref = git_ref.trim();
        ensure!(
            !clean_ref.is_empty()
                && clean_ref.len() <= 128
                && clean_ref
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/')),
            "Invalid git ref."
        );
        let mut url = self
            .base
            .join(&format!("repos/{owner}/{name}/contents/"))?;
        {
            let mut segs = url
                .path_segments_mut()
                .map_err(|_| anyhow!("Invalid URL"))?;
            segs.pop_if_empty();
            for part in path.split('/') {
                ensure!(
                    !part.is_empty() && part != "." && part != "..",
                    "Invalid file path."
                );
                segs.push(part);
            }
        }
        url.query_pairs_mut().append_pair("ref", clean_ref);
        let mut resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .header("Accept", "application/vnd.github.raw+json")
            .send()
            .await
            .map_err(|_| anyhow!("Could not reach GitHub API."))?;
        ensure!(
            resp.status().is_success(),
            "GitHub returned HTTP {} fetching {}.",
            resp.status(),
            path
        );
        const MAX_RAW_BYTES: usize = 8 * 1024 * 1024;
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            ensure!(
                bytes.len() + chunk.len() <= MAX_RAW_BYTES,
                "Notebook file exceeds the 8 MB limit."
            );
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

#[derive(Deserialize)]
pub struct CreateGitHubConn {
    #[serde(default)]
    pub label: String,
    pub token: String,
}

#[derive(Deserialize)]
pub struct UpdateGitHubConn {
    pub label: String,
    pub token: Option<String>,
}

fn valid_label(label: &str) -> bool {
    !label.is_empty() && label.len() <= 64 && !label.chars().any(char::is_control)
}

fn pick_unique_label(base: &str, existing: &[String]) -> String {
    let trimmed = base.trim();
    let base_clean = if trimmed.is_empty() { "GitHub" } else { trimmed };
    let candidate = base_clean.chars().take(64).collect::<String>();
    if !existing.iter().any(|l| l == &candidate) {
        return candidate;
    }
    for n in 2..=99 {
        let suffix = format!(" {n}");
        let max_base = 64usize.saturating_sub(suffix.len());
        let next = format!("{}{}", base_clean.chars().take(max_base).collect::<String>(), suffix);
        if !existing.iter().any(|l| l == &next) {
            return next;
        }
    }
    candidate
}

#[derive(Deserialize)]
pub struct ReposQuery {
    pub page: Option<u32>,
    pub search: Option<String>,
}

#[derive(Deserialize)]
pub struct RefQuery {
    pub repo: String,
    #[serde(rename = "ref", default = "default_main")]
    pub git_ref: String,
}

fn default_main() -> String {
    "main".to_string()
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view GitHub connections.");
    };
    let rows = query(
        "SELECT id, label, github_username, checked_at, created_at
         FROM github_connections
         WHERE user_id = $1
         ORDER BY label ASC",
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
                        "github_username": r.get::<String, _>("github_username"),
                        "checked_at": r.get::<Option<DateTime<Utc>>, _>("checked_at"),
                        "created_at": r.get::<DateTime<Utc>, _>("created_at"),
                    })
                })
                .collect();
            (StatusCode::OK, Json(json!({ "ok": true, "connections": connections })))
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not load GitHub connections."),
    }
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateGitHubConn>,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to connect GitHub.");
    };
    let raw_label = input.label.trim();
    let token = input.token.trim();
    if (!raw_label.is_empty() && !valid_label(raw_label)) || token.is_empty() || token.len() > 512 {
        return error(StatusCode::BAD_REQUEST, "Provide a valid GitHub token (and optional connection name up to 64 chars).");
    }
    let client = match GitHubClient::new(&api_base()) {
        Ok(c) => c,
        Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    };
    let login = match client.verify_user(token).await {
        Ok(u) => u,
        Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
    };

    let label = if raw_label.is_empty() {
        let existing: Vec<String> = query("SELECT label FROM github_connections WHERE user_id = $1")
            .bind(&user.user_id)
            .fetch_all(state.db.pool())
            .await
            .map(|rows| rows.into_iter().map(|r| r.get::<String, _>("label")).collect())
            .unwrap_or_default();
        pick_unique_label(&login, &existing)
    } else {
        raw_label.to_string()
    };

    let id = format!("ghc_{}", Uuid::new_v4());
    let Ok(sealed) = seal(&storage_key(&state), &user.user_id, &id, token) else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not encrypt token.");
    };

    let res = query(
        "INSERT INTO github_connections (id, user_id, label, github_username, sealed_token, checked_at)
         SELECT $1, $2, $3, $4, $5, NOW()
         WHERE (SELECT COUNT(*) FROM github_connections WHERE user_id = $2) < 16
         ON CONFLICT (user_id, label) DO NOTHING",
    )
    .bind(&id)
    .bind(&user.user_id)
    .bind(&label)
    .bind(&login)
    .bind(sealed)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(r) if r.rows_affected() == 1 => (
            StatusCode::CREATED,
            Json(json!({
                "ok": true,
                "connection": {
                    "id": id,
                    "label": label,
                    "github_username": login,
                }
            })),
        ),
        Ok(_) => error(StatusCode::CONFLICT, "Label already in use or connection limit reached."),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not save GitHub connection."),
    }
}

pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<UpdateGitHubConn>,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to edit a GitHub connection.");
    };
    let label = input.label.trim();
    let token = input.token.as_deref().map(str::trim).filter(|s| !s.is_empty());
    if !valid_label(label) || token.is_some_and(|t| t.len() > 512) {
        return error(StatusCode::BAD_REQUEST, "Provide a valid connection name (and optional replacement token).");
    }

    let (new_login, new_sealed) = if let Some(tok) = token {
        let client = match GitHubClient::new(&api_base()) {
            Ok(c) => c,
            Err(err) => return error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
        };
        let login = match client.verify_user(tok).await {
            Ok(u) => u,
            Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
        };
        let Ok(sealed) = seal(&storage_key(&state), &user.user_id, &id, tok) else {
            return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not encrypt token.");
        };
        (Some(login), Some(sealed))
    } else {
        (None, None)
    };

    match query(
        "UPDATE github_connections
         SET label = $3,
             github_username = COALESCE($4, github_username),
             sealed_token = COALESCE($5, sealed_token),
             checked_at = CASE WHEN $5 IS NOT NULL THEN NOW() ELSE checked_at END
         WHERE id = $1 AND user_id = $2",
    )
    .bind(&id)
    .bind(&user.user_id)
    .bind(label)
    .bind(new_login)
    .bind(new_sealed)
    .execute(state.db.pool())
    .await
    {
        Ok(r) if r.rows_affected() == 1 => (StatusCode::OK, Json(json!({ "ok": true, "label": label }))),
        Ok(_) => error(StatusCode::NOT_FOUND, "GitHub connection not found."),
        Err(sqlx_core::error::Error::Database(err)) if err.is_unique_violation() => {
            error(StatusCode::CONFLICT, "This connection name is already in use.")
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not update GitHub connection."),
    }
}

pub async fn disconnect(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to disconnect GitHub.");
    };
    match query("DELETE FROM github_connections WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&user.user_id)
        .execute(state.db.pool())
        .await
    {
        Ok(r) if r.rows_affected() == 1 => (StatusCode::OK, Json(json!({ "ok": true }))),
        Ok(_) => error(StatusCode::NOT_FOUND, "GitHub connection not found."),
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not disconnect GitHub."),
    }
}

async fn resolve_connection_token(
    state: &AppState,
    user_id: &str,
    connection_id: Option<&str>,
) -> Result<(String, String, String)> {
    let row = match connection_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => query(
            "SELECT id, github_username, sealed_token FROM github_connections WHERE id = $1 AND user_id = $2",
        )
        .bind(id)
        .bind(user_id)
        .fetch_optional(state.db.pool())
        .await?
        .ok_or_else(|| anyhow!("GitHub connection not found."))?,
        None => {
            let rows = query(
                "SELECT id, github_username, sealed_token FROM github_connections WHERE user_id = $1 ORDER BY created_at ASC",
            )
            .bind(user_id)
            .fetch_all(state.db.pool())
            .await?;
            ensure!(!rows.is_empty(), "No GitHub account connected. Add one in Integrations → Accounts.");
            ensure!(
                rows.len() == 1,
                "Multiple GitHub connections exist; specify connection_id."
            );
            rows.into_iter().next().unwrap()
        }
    };
    let id: String = row.get("id");
    let username: String = row.get("github_username");
    let sealed: Vec<u8> = row.get("sealed_token");
    let token = unseal(&storage_key(state), user_id, &id, sealed)?;
    Ok((id, username, token))
}

pub async fn repos(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ReposQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to list GitHub repositories.");
    };
    let (_, username, token) = match resolve_connection_token(&state, &user.user_id, Some(&id)).await {
        Ok(v) => v,
        Err(e) => return error(StatusCode::NOT_FOUND, &e.to_string()),
    };
    let client = match GitHubClient::new(&api_base()) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    match client
        .list_repos(&token, q.page.unwrap_or(1), q.search.as_deref().unwrap_or(""))
        .await
    {
        Ok(repos) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "github_username": username, "repos": repos })),
        ),
        Err(e) => error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

pub async fn resolve_repo_ref(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RefQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to inspect GitHub refs.");
    };
    let (_, _, token) = match resolve_connection_token(&state, &user.user_id, Some(&id)).await {
        Ok(v) => v,
        Err(e) => return error(StatusCode::NOT_FOUND, &e.to_string()),
    };
    let client = match GitHubClient::new(&api_base()) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    match client.resolve_ref(&token, &q.repo, &q.git_ref).await {
        Ok(info) => (StatusCode::OK, Json(json!({ "ok": true, "commit": info }))),
        Err(e) => error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct BranchesQuery {
    pub repo: String,
}

pub async fn branches(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<BranchesQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to list GitHub branches.");
    };
    let (_, _, token) = match resolve_connection_token(&state, &user.user_id, Some(&id)).await {
        Ok(v) => v,
        Err(e) => return error(StatusCode::NOT_FOUND, &e.to_string()),
    };
    let client = match GitHubClient::new(&api_base()) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    match client.list_branches(&token, &q.repo).await {
        Ok(branches) => (StatusCode::OK, Json(json!({ "ok": true, "branches": branches }))),
        Err(e) => error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

pub async fn notebooks(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RefQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to list GitHub notebooks.");
    };
    let (_, _, token) = match resolve_connection_token(&state, &user.user_id, Some(&id)).await {
        Ok(v) => v,
        Err(e) => return error(StatusCode::NOT_FOUND, &e.to_string()),
    };
    let client = match GitHubClient::new(&api_base()) {
        Ok(c) => c,
        Err(e) => return error(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    match client.list_notebooks(&token, &q.repo, &q.git_ref).await {
        Ok(notebooks) => (StatusCode::OK, Json(json!({ "ok": true, "notebooks": notebooks }))),
        Err(e) => error(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

pub async fn mcp_list_repos(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let conn_id = args.get("connection_id").and_then(Value::as_str);
    let (id, username, token) = resolve_connection_token(state, &principal.user_id, conn_id).await?;
    let client = GitHubClient::new(&api_base())?;
    let page = args.get("page").and_then(Value::as_u64).unwrap_or(1) as u32;
    let search = args.get("search").and_then(Value::as_str).unwrap_or("");
    let repos = client.list_repos(&token, page, search).await?;
    Ok(json!({
        "connection_id": id,
        "github_username": username,
        "repos": repos,
    }))
}

pub async fn resolve_ref_for_user(
    state: &AppState,
    user_id: &str,
    repo: &str,
    git_ref: &str,
) -> Result<String> {
    let (_, _, token) = resolve_connection_token(state, user_id, None).await?;
    let client = GitHubClient::new(&api_base())?;
    let info = client.resolve_ref(&token, repo, git_ref).await?;
    info.get("sha")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .ok_or_else(|| anyhow!("Missing commit SHA"))
}

pub async fn fetch_raw_file_for_user(
    state: &AppState,
    user_id: &str,
    repo: &str,
    path: &str,
    git_ref: &str,
) -> Result<Vec<u8>> {
    let rows = query(
        "SELECT id, sealed_token FROM github_connections WHERE user_id = $1 ORDER BY created_at ASC",
    )
    .bind(user_id)
    .fetch_all(state.db.pool())
    .await?;
    ensure!(!rows.is_empty(), "No GitHub account connected.");
    let client = GitHubClient::new(&api_base())?;
    let key = storage_key(state);
    let mut last_err = anyhow!("Could not fetch file from GitHub.");
    for row in rows {
        let id: String = row.get("id");
        let sealed: Vec<u8> = row.get("sealed_token");
        let Ok(token) = unseal(&key, user_id, &id, sealed) else {
            continue;
        };
        match client.fetch_raw_file(&token, repo, path, git_ref).await {
            Ok(bytes) => return Ok(bytes),
            Err(err) => last_err = err,
        }
    }
    Err(last_err)
}

pub async fn mcp_get_repo_ref(
    state: &AppState,
    principal: &AuthPrincipal,
    args: &Value,
) -> Result<Value> {
    let repo = args
        .get("repo")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("repo (owner/name) is required"))?;
    let git_ref = args
        .get("ref")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("main");
    let conn_id = args.get("connection_id").and_then(Value::as_str);
    let (_, _, token) = resolve_connection_token(state, &principal.user_id, conn_id).await?;
    let client = GitHubClient::new(&api_base())?;
    client.resolve_ref(&token, repo, git_ref).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::get, Router};
    use tokio::net::TcpListener;

    #[test]
    fn github_tokens_are_owner_and_connection_bound() {
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[7; 32]).unwrap());
        let sealed = seal(&key, "user-1", "ghc-1", "ghp_secret123").unwrap();
        assert_eq!(unseal(&key, "user-1", "ghc-1", sealed.clone()).unwrap(), "ghp_secret123");
        assert!(unseal(&key, "user-2", "ghc-1", sealed.clone()).is_err());
        assert!(unseal(&key, "user-1", "ghc-2", sealed).is_err());
    }

    #[tokio::test]
    async fn github_client_verifies_lists_repos_and_resolves_ref() {
        let app = Router::new()
            .route("/user", get(|| async { Json(json!({ "login": "octocat" })) }))
            .route(
                "/user/repos",
                get(|| async {
                    Json(json!([
                        { "full_name": "octocat/ml-train", "private": true, "default_branch": "main", "html_url": "https://github.com/octocat/ml-train" }
                    ]))
                }),
            )
            .route(
                "/repos/octocat/ml-train/commits/main",
                get(|| async {
                    Json(json!({
                        "sha": "0123456789abcdef0123456789abcdef01234567",
                        "commit": { "message": "Initial training script" }
                    }))
                }),
            )
            .route(
                "/repos/octocat/ml-train/branches",
                get(|| async {
                    Json(json!([
                        { "name": "main", "commit": { "sha": "0123456789abcdef0123456789abcdef01234567" } },
                        { "name": "dev", "commit": { "sha": "fedcba9876543210fedcba9876543210fedcba98" } }
                    ]))
                }),
            )
            .route(
                "/repos/octocat/ml-train/git/trees/main",
                get(|| async {
                    Json(json!({
                        "tree": [
                            { "path": "README.md", "type": "blob" },
                            { "path": "notebooks/train.ipynb", "type": "blob" },
                            { "path": ".ipynb_checkpoints/train-checkpoint.ipynb", "type": "blob" },
                            { "path": "eval.ipynb", "type": "blob" }
                        ]
                    }))
                }),
            )
            .route(
                "/repos/octocat/ml-train/contents/notebooks/train.ipynb",
                get(|headers: HeaderMap| async move {
                    assert_eq!(headers["authorization"], "Bearer tok");
                    assert_eq!(headers["accept"], "application/vnd.github.raw+json");
                    "{\"nbformat\":4,\"cells\":[]}"
                }),
            );
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let client = GitHubClient::new(&format!("http://{addr}")).unwrap();
        assert_eq!(client.verify_user("tok").await.unwrap(), "octocat");
        let repos = client.list_repos("tok", 1, "ml-").await.unwrap();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].full_name, "octocat/ml-train");
        let info = client.resolve_ref("tok", "octocat/ml-train", "main").await.unwrap();
        assert_eq!(info["sha"], "0123456789abcdef0123456789abcdef01234567");
        let branches = client.list_branches("tok", "octocat/ml-train").await.unwrap();
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0]["name"], "main");
        let nbs = client.list_notebooks("tok", "octocat/ml-train", "main").await.unwrap();
        assert_eq!(nbs, vec!["eval.ipynb".to_string(), "notebooks/train.ipynb".to_string()]);
        let raw = client
            .fetch_raw_file("tok", "octocat/ml-train", "notebooks/train.ipynb", "main")
            .await
            .unwrap();
        assert_eq!(String::from_utf8(raw).unwrap(), "{\"nbformat\":4,\"cells\":[]}");
    }
}
