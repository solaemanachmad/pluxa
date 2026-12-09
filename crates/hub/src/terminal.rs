use crate::{auth, AppState};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const COMMAND_TIMEOUT: u64 = 60;

#[derive(Deserialize)]
pub struct TerminalCommand {
    command: String,
}

type Response = (StatusCode, Json<Value>);

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message })))
}

async fn operator(state: &AppState, headers: &HeaderMap) -> Option<auth::AuthPrincipal> {
    let principal = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (principal.user_id != "system").then_some(principal)
}

pub async fn history(
    State(state): State<AppState>,
    Path(device): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(principal) = operator(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to the Pluxa console.");
    };
    match state.db.terminal_history(&principal.user_id, &device).await {
        Ok(jobs) => (StatusCode::OK, Json(json!({ "jobs": jobs }))),
        Err(err) => {
            tracing::error!(%err, "Could not read terminal job history");
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not read terminal history.",
            )
        }
    }
}

pub async fn execute(
    State(state): State<AppState>,
    Path(device): Path<String>,
    headers: HeaderMap,
    Json(request): Json<TerminalCommand>,
) -> Response {
    let Some(principal) = operator(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to the Pluxa console.");
    };
    if request.command.trim().is_empty() || request.command.len() > 8192 {
        return error(StatusCode::BAD_REQUEST, "Enter a command of up to 8 KiB.");
    }
    let visible_devices = state
        .registry
        .list_devices_for(&principal.user_id, principal.is_admin())
        .await;
    let Some(target) = visible_devices
        .iter()
        .find(|target| target.device_id == device)
    else {
        return error(StatusCode::NOT_FOUND, "Device is unavailable.");
    };
    if !target.mode.allows_shell() {
        return error(StatusCode::FORBIDDEN, "Terminal access requires Full mode.");
    }

    let job_id = Uuid::new_v4().to_string();
    match state
        .db
        .begin_terminal_job(&job_id, &principal.user_id, &device)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            return error(
                StatusCode::CONFLICT,
                "A terminal command is already running on this device.",
            )
        }
        Err(err) => {
            tracing::error!(%err, "Could not record terminal job");
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Could not start terminal job.",
            );
        }
    }

    let result = state
        .registry
        .invoke_on_device(
            &principal.user_id,
            principal.is_admin(),
            &device,
            "run",
            json!({ "command": request.command }),
            COMMAND_TIMEOUT,
        )
        .await;
    let (status, exit_code, output) = match result {
        Ok((true, output)) => {
            let exit_code = output
                .get("exit_code")
                .and_then(Value::as_i64)
                .and_then(|code| i32::try_from(code).ok());
            let status = if exit_code == Some(0) {
                "succeeded"
            } else {
                "failed"
            };
            (status, exit_code, output)
        }
        Ok((false, _)) | Err(_) => (
            "failed",
            None,
            json!({ "stderr": "The device could not complete the command." }),
        ),
    };
    if let Err(err) = state
        .db
        .finish_terminal_job(&job_id, status, exit_code)
        .await
    {
        tracing::error!(%err, %job_id, "Could not finish terminal job");
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The command was dispatched. Its final status could not be saved.",
        );
    }
    (
        StatusCode::OK,
        Json(json!({ "id": job_id, "status": status, "output": output })),
    )
}
