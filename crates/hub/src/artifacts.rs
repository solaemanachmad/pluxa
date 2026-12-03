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
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(60));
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
