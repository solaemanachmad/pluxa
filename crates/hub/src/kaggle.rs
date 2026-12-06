use crate::{auth, AppState};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{DateTime, Utc};
use rand_core::{OsRng, RngCore};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx_core::{query::query, row::Row};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

type Response = (StatusCode, Json<Value>);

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

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(
            StatusCode::UNAUTHORIZED,
            "Sign in to see Kaggle connections.",
        );
    };
    let Ok(rows) = query("SELECT id, label, notebook, checked_at FROM kaggle_connections WHERE user_id = $1 ORDER BY label")
        .bind(user).fetch_all(state.db.pool()).await else { return database_error() };
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.get::<String, _>("id"),
                "label": row.get::<String, _>("label"),
                "notebook": row.get::<String, _>("notebook"),
                "checked_at": row.get::<Option<DateTime<Utc>>, _>("checked_at")
            })
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({"available": state.kaggle.is_some(), "connections": items})),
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
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let label = input.label.trim();
    let notebook = input.notebook.trim();
    let token = input.token.as_deref().unwrap_or_default().trim();
    if !valid_label(label) || !valid_notebook(notebook) || !valid_token(token) {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a name, an owner/slug notebook, and a Kaggle API token.",
        );
    }
    let id = Uuid::new_v4().to_string();
    let Ok(sealed) = seal(&service.0.key, &user, &id, token) else {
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
    let Some(service) = &state.kaggle else {
        return disabled();
    };
    let label = input.label.trim();
    let notebook = input.notebook.trim();
    let token = input.token.as_deref().map(str::trim);
    if !valid_label(label)
        || !valid_notebook(notebook)
        || token.is_some_and(|token| !valid_token(token))
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a name, an owner/slug notebook, and a valid replacement token if needed.",
        );
    }
    let sealed = match token
        .map(|token| seal(&service.0.key, &user, &id, token))
        .transpose()
    {
        Ok(sealed) => sealed,
        Err(_) => return database_error(),
    };
    match query(
        "UPDATE kaggle_connections
         SET label = $3, notebook = $4, sealed_token = COALESCE($5, sealed_token),
             checked_at = CASE WHEN notebook <> $4 OR $5 IS NOT NULL THEN NULL ELSE checked_at END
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

#[cfg(test)]
mod tests {
    use super::*;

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
