use crate::{auth, db::ArtifactMutation, AppState};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

const MAX_SIZE: i64 = 25 * 1024 * 1024;
const MAX_CHUNK: usize = 1024 * 1024;

#[derive(Deserialize)]
pub struct CreateArtifact {
    name: String,
    size: i64,
    sha256: String,
    job_id: Option<String>,
}

async fn owner(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let user = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (user.user_id != "system").then_some(user.user_id)
}

fn failure(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn unauthorized() -> Response {
    failure(StatusCode::UNAUTHORIZED, "Sign in to manage artifacts.")
}

fn missing() -> Response {
    failure(StatusCode::NOT_FOUND, "Artifact or chunk unavailable.")
}

fn database_error(err: anyhow::Error) -> Response {
    tracing::error!(%err, "Artifact database operation failed");
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Artifact operation failed.",
    )
}

fn mutation(result: anyhow::Result<ArtifactMutation>) -> Response {
    match result {
        Ok(ArtifactMutation::Saved(artifact)) => {
            Json(json!({ "artifact": artifact })).into_response()
        }
        Ok(ArtifactMutation::Missing) => missing(),
        Ok(ArtifactMutation::Conflict) => failure(
            StatusCode::CONFLICT,
            "Chunk offset or upload state does not match.",
        ),
        Ok(ArtifactMutation::InvalidDigest) => failure(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Artifact SHA-256 verification failed.",
        ),
        Err(err) => database_error(err),
    }
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateArtifact>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    if input.name.trim().is_empty()
        || input.name.len() > 255
        || matches!(input.name.as_str(), "." | "..")
        || input
            .name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
        || !(0..=MAX_SIZE).contains(&input.size)
        || input
            .job_id
            .as_deref()
            .is_some_and(|id| Uuid::parse_str(id).is_err())
        || input.sha256.len() != 64
        || !input
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return failure(
            StatusCode::BAD_REQUEST,
            "Provide a filename, size up to 25 MiB, and lowercase SHA-256.",
        );
    }
    match state
        .db
        .create_artifact(
            &Uuid::new_v4().to_string(),
            &user,
            &input.name,
            input.size,
            &input.sha256,
            input.job_id.as_deref(),
        )
        .await
    {
        Ok(Some(artifact)) => {
            (StatusCode::CREATED, Json(json!({ "artifact": artifact }))).into_response()
        }
        Ok(None) => failure(
            StatusCode::CONFLICT,
            "Artifact storage quota reached or associated job is unavailable.",
        ),
        Err(err) => database_error(err),
    }
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    match state.db.list_artifacts(&user).await {
        Ok(artifacts) => Json(json!({ "artifacts": artifacts })).into_response(),
        Err(err) => database_error(err),
    }
}

pub async fn append(
    State(state): State<AppState>,
    Path((id, offset)): Path<(String, i64)>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    if !(0..MAX_SIZE).contains(&offset) || bytes.is_empty() || bytes.len() > MAX_CHUNK {
        return failure(
            StatusCode::BAD_REQUEST,
            "A chunk must contain 1 byte to 1 MiB at a valid offset.",
        );
    }
    mutation(state.db.append_artifact(&user, &id, offset, &bytes).await)
}

pub async fn finish(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    mutation(state.db.finalize_artifact(&user, &id).await)
}

pub async fn download(
    State(state): State<AppState>,
    Path((id, offset)): Path<(String, i64)>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    match state.db.artifact_chunk(&user, &id, offset).await {
        Ok(Some(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/octet-stream"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Ok(None) => missing(),
        Err(err) => database_error(err),
    }
}

#[derive(Deserialize)]
pub struct Retention {
    hours: i32,
}

#[derive(Deserialize)]
pub struct Transfer {
    from: String,
    source: String,
    to: String,
    target: String,
    chunk: Option<usize>,
    job: Option<String>,
    ttl: Option<i32>,
}

pub async fn retention(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Retention>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    if !(1..=720).contains(&input.hours) {
        return failure(
            StatusCode::BAD_REQUEST,
            "Retention must be between 1 and 720 hours.",
        );
    }
    match state.db.set_retention(&user, &id, input.hours).await {
        Ok(Some(artifact)) => Json(json!({ "artifact": artifact })).into_response(),
        Ok(None) => missing(),
        Err(err) => database_error(err),
    }
}

pub async fn transfer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<Transfer>,
) -> Response {
    use base64::{engine::general_purpose::STANDARD, Engine as _};

    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    let chunk_size = input.chunk.unwrap_or(MAX_CHUNK);
    let ttl = input.ttl.unwrap_or(168);
    if input.from.is_empty()
        || input.to.is_empty()
        || input.source.is_empty()
        || input.target.is_empty()
        || !(1..=MAX_CHUNK).contains(&chunk_size)
        || !(1..=720).contains(&ttl)
        || input.job.as_deref().is_some_and(|id| Uuid::parse_str(id).is_err())
    {
        return failure(
            StatusCode::BAD_REQUEST,
            "Provide source/target devices, paths, chunk up to 1 MiB, and TTL 1..720 hours.",
        );
    }

    let devices = state.registry.list_devices_for(&user, false).await;
    let Some(source_dev) = devices.iter().find(|d| d.device_id == input.from) else {
        return failure(StatusCode::NOT_FOUND, "Source device is offline.");
    };
    if !devices.iter().any(|d| d.device_id == input.to) {
        return failure(StatusCode::NOT_FOUND, "Target device is offline.");
    }
    let source_instance = source_dev.agent_instance.clone().unwrap_or_default();

    let first = state
        .registry
        .invoke_on_device(
            &user,
            false,
            &input.from,
            "read",
            json!({ "path": input.source, "offset": 0, "length": chunk_size, "binary": true }),
            30,
        )
        .await;
    let (total, first_bytes, mut eof) = match first {
        Ok((true, data)) => {
            let total = data.get("total").and_then(|v| v.as_i64()).unwrap_or(-1);
            let eof = data.get("eof").and_then(|v| v.as_bool()).unwrap_or(true);
            let b64 = data
                .get("content_base64")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let Ok(bytes) = STANDARD.decode(b64) else {
                return failure(StatusCode::BAD_GATEWAY, "Source returned invalid chunk data.");
            };
            if !(0..=MAX_SIZE).contains(&total) {
                return failure(StatusCode::BAD_REQUEST, "Source file exceeds 25 MiB limit.");
            }
            (total, bytes, eof)
        }
        Ok((false, err)) => return failure(StatusCode::BAD_GATEWAY, &err.to_string()),
        Err(err) => return failure(StatusCode::BAD_GATEWAY, &err.to_string()),
    };

    let name = std::path::Path::new(&input.target)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty() && n.len() <= 255)
        .unwrap_or("transfer.bin");
    let id = Uuid::new_v4().to_string();
    let Some(mut artifact) = (match state
        .db
        .start_transfer(
            &id,
            &user,
            name,
            total,
            ttl,
            input.job.as_deref(),
            &input.from,
            &source_instance,
        )
        .await
    {
        Ok(res) => res,
        Err(err) => return database_error(err),
    }) else {
        return failure(
            StatusCode::CONFLICT,
            "Artifact storage quota reached or associated job is unavailable.",
        );
    };

    if !first_bytes.is_empty() {
        match state.db.append_artifact(&user, &id, 0, &first_bytes).await {
            Ok(ArtifactMutation::Saved(saved)) => artifact = saved,
            Ok(_) => return failure(StatusCode::CONFLICT, "Could not stage initial chunk."),
            Err(err) => return database_error(err),
        }
    }

    let mut offset = first_bytes.len() as i64;
    while !eof {
        let same_instance = state
            .registry
            .list_devices_for(&user, false)
            .await
            .into_iter()
            .find(|d| d.device_id == input.from)
            .and_then(|d| d.agent_instance)
            .unwrap_or_default()
            == source_instance;
        if !same_instance {
            if let Ok(Some(interrupted)) = state.db.interrupt_transfer(&user, &id).await {
                artifact = interrupted;
            }
            return (
                StatusCode::CONFLICT,
                Json(json!({ "error": "Transfer interrupted by agent restart.", "artifact": artifact })),
            )
                .into_response();
        }
        let next = state
            .registry
            .invoke_on_device(
                &user,
                false,
                &input.from,
                "read",
                json!({ "path": input.source, "offset": offset, "length": chunk_size, "binary": true }),
                30,
            )
            .await;
        let bytes = match next {
            Ok((true, data)) => {
                eof = data.get("eof").and_then(|v| v.as_bool()).unwrap_or(true);
                let b64 = data
                    .get("content_base64")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                match STANDARD.decode(b64) {
                    Ok(b) if !b.is_empty() => b,
                    _ => break,
                }
            }
            _ => {
                if let Ok(Some(interrupted)) = state.db.interrupt_transfer(&user, &id).await {
                    artifact = interrupted;
                }
                return (
                    StatusCode::CONFLICT,
                    Json(json!({ "error": "Transfer interrupted by agent disconnect.", "artifact": artifact })),
                )
                    .into_response();
            }
        };
        match state.db.append_artifact(&user, &id, offset, &bytes).await {
            Ok(ArtifactMutation::Saved(saved)) => artifact = saved,
            Ok(_) => {
                if let Ok(Some(interrupted)) = state.db.interrupt_transfer(&user, &id).await {
                    artifact = interrupted;
                }
                return (
                    StatusCode::CONFLICT,
                    Json(json!({ "error": "Transfer interrupted.", "artifact": artifact })),
                )
                    .into_response();
            }
            Err(err) => return database_error(err),
        }
        offset += bytes.len() as i64;
    }

    let Some((completed, body)) = (match state.db.finish_transfer(&user, &id).await {
        Ok(res) => res,
        Err(err) => return database_error(err),
    }) else {
        if let Ok(Some(interrupted)) = state.db.interrupt_transfer(&user, &id).await {
            artifact = interrupted;
        }
        return (
            StatusCode::CONFLICT,
            Json(json!({ "error": "Transfer interrupted before completion.", "artifact": artifact })),
        )
            .into_response();
    };

    let write = state
        .registry
        .invoke_on_device(
            &user,
            false,
            &input.to,
            "write",
            json!({
                "path": input.target,
                "content_base64": STANDARD.encode(&body),
                "sha256": completed.sha256,
            }),
            30,
        )
        .await;
    match write {
        Ok((true, _)) => (StatusCode::CREATED, Json(json!({ "artifact": completed }))).into_response(),
        Ok((false, err)) => failure(StatusCode::BAD_GATEWAY, &err.to_string()),
        Err(err) => failure(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

pub async fn remove(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return unauthorized();
    };
    match state.db.delete_artifact(&user, &id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => missing(),
        Err(err) => database_error(err),
    }
}

pub async fn cleanup(state: AppState) {
    let secs = std::env::var("PLUXA_RETENTION_INTERVAL")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60)
        .clamp(5, 3600);
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(secs));
    loop {
        timer.tick().await;
        if let Err(err) = state.db.purge_device_jobs().await {
            tracing::warn!(%err, "Could not purge expired device jobs");
        }
        if let Err(err) = state.db.purge_artifacts().await {
            tracing::warn!(%err, "Could not purge expired artifacts");
        }
    }
}
