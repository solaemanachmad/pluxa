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

fn default_kind() -> String {
    "inspect".to_string()
}

#[derive(Deserialize)]
pub struct SubmitJob {
    device: String,
    idempotency_key: String,
    #[serde(default = "default_kind")]
    kind: String,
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
        || !matches!(request.kind.as_str(), "inspect" | "deep")
        || !(-2..=2).contains(&request.priority)
        || !(0..=300).contains(&request.delay_seconds)
    {
        return error(
            StatusCode::BAD_REQUEST,
            "Provide a device ID, idempotency key, valid kind, priority from -2 to 2, and delay from 0 to 300 seconds.",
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
            &request.kind,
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

async fn invoke_leased(
    state: &AppState,
    job: &crate::db::DeviceJob,
    tool: &str,
    args: Value,
    progress: i16,
    stage: &str,
) -> Option<anyhow::Result<(bool, Value)>> {
    if !state.db.renew_job(&job.id, progress, stage).await.ok()? {
        return None;
    }
    let mut call = std::pin::pin!(state.registry.invoke_on_device(
        &job.user_id,
        false,
        &job.device_id,
        tool,
        args,
        60,
    ));
    let mut heartbeat = tokio::time::interval(Duration::from_secs(10));
    heartbeat.tick().await;
    loop {
        tokio::select! {
            res = &mut call => return Some(res),
            _ = heartbeat.tick() => {
                match state.db.renew_job(&job.id, progress, stage).await {
                    Ok(true) => {}
                    _ => return None,
                }
            }
        }
    }
}

async fn run_next(state: &AppState) -> anyhow::Result<()> {
    let Some(job) = state.db.claim_device_job().await? else {
        return Ok(());
    };
    let Some(info_res) = invoke_leased(state, &job, "info", json!({}), 25, "system").await else {
        return state.db.finish_device_job(&job.id, "cancelled", None).await;
    };
    let (status, output) = match info_res {
        Ok((true, value)) => {
            let mut summary = json!({
                "os": public_detail(&value, "os"),
                "arch": public_detail(&value, "arch"),
                "mode": public_detail(&value, "mode"),
            });
            if job.kind == "deep" {
                let Some(files_res) =
                    invoke_leased(state, &job, "files", json!({ "path": "." }), 65, "workspace")
                        .await
                else {
                    return state.db.finish_device_job(&job.id, "cancelled", None).await;
                };
                if let Ok((true, listed)) = files_res {
                    let count = listed
                        .get("entries")
                        .and_then(Value::as_array)
                        .map(|items| items.len());
                    summary["entries"] = json!(count);
                }
            }
            ("completed", Some(summary))
        }
        Ok((false, _)) => ("retryable", None),
        Err(_) => ("interrupted", None),
    };
    state.db.finish_device_job(&job.id, status, output).await
}
