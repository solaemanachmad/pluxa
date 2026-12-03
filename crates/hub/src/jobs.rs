use crate::{auth, AppState};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct SubmitJob {
    device: String,
    idempotency_key: String,
    #[serde(default)]
    priority: i16,
    #[serde(default)]
    delay_seconds: i32,
}

type Response = (StatusCode, Json<Value>);

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message })))
}

async fn principal(state: &AppState, headers: &HeaderMap) -> Option<auth::AuthPrincipal> {
    let user = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (user.user_id != "system").then_some(user)
}

pub async fn submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<SubmitJob>,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to submit a job.");
    };
    if request.device.is_empty()
        || request.device.len() > 128
        || request.idempotency_key.is_empty()
        || request.idempotency_key.len() > 128
        || !(-2..=2).contains(&request.priority)
        || !(0..=300).contains(&request.delay_seconds)
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a device ID, idempotency key, priority from -2 to 2, and delay from 0 to 300 seconds.",
        );
    }
    let devices = state.registry.list_devices_for(&user.user_id, false).await;
    if !devices
        .iter()
        .any(|device| device.device_id == request.device)
    {
        return error(StatusCode::NOT_FOUND, "Device is unavailable.");
    }

    match state
        .db
        .submit_device_job(
            &Uuid::new_v4().to_string(),
            &user.user_id,
            &request.device,
            &request.idempotency_key,
            request.priority,
            request.delay_seconds,
        )
        .await
    {
        Ok(Some(job)) => (StatusCode::ACCEPTED, Json(json!({ "job": job }))),
        Ok(None) => error(
            StatusCode::CONFLICT,
            "The key was used with different parameters or the queue is full.",
        ),
        Err(err) => {
            tracing::error!(%err, "Could not submit a device job");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not submit the job.",
            )
        }
    }
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view jobs.");
    };
    match state.db.list_device_jobs(&user.user_id).await {
        Ok(jobs) => (StatusCode::OK, Json(json!({ "jobs": jobs }))),
        Err(err) => {
            tracing::error!(%err, "Could not list device jobs");
            error(StatusCode::INTERNAL_SERVER_ERROR, "Could not list jobs.")
        }
    }
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to cancel a job.");
    };
    match state.db.cancel_device_job(&user.user_id, &id).await {
        Ok(Some(status)) => (StatusCode::OK, Json(json!({ "id": id, "status": status }))),
        Ok(None) => error(StatusCode::NOT_FOUND, "No cancellable job was found."),
        Err(err) => {
            tracing::error!(%err, "Could not cancel device job");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not cancel the job.",
            )
        }
    }
}

pub async fn worker(state: AppState) {
    let mut interval = tokio::time::interval(Duration::from_secs(1));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if let Err(err) = run_next(&state).await {
            tracing::error!(%err, "Device job worker error");
        }
    }
}

fn public_detail<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| text.len() <= 64)
}

async fn run_next(state: &AppState) -> anyhow::Result<()> {
    let Some(job) = state.db.claim_device_job().await? else {
        return Ok(());
    };
    let result = state
        .registry
        .invoke_on_device(&job.user_id, false, &job.device_id, "info", json!({}), 10)
        .await;
    let (status, output) = match result {
        Ok((true, value)) => (
            "completed",
            Some(json!({
                "os": public_detail(&value, "os"),
                "arch": public_detail(&value, "arch"),
                "mode": public_detail(&value, "mode"),
            })),
        ),
        Ok((false, _)) => ("retryable", None),
        Err(_) => ("interrupted", None),
    };
    state.db.finish_device_job(&job.id, status, output).await
}
