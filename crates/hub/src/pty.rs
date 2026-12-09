use crate::{auth, AppState};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

type Response = (StatusCode, Json<Value>);

#[derive(Deserialize)]
pub struct Dimensions {
    rows: Option<u16>,
    cols: Option<u16>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Read { cursor: u64 },
    Write { text: String },
    Resize { rows: u16, cols: u16 },
    Close,
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message })))
}

async fn owner(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let user = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (user.user_id != "system").then_some(user.user_id)
}

fn db_error(err: anyhow::Error) -> Response {
    tracing::error!(%err, "PTY session database operation failed");
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Could not access terminal sessions.",
    )
}

async fn current_instance(state: &AppState, user: &str, device: &str) -> Option<String> {
    state
        .registry
        .list_devices_for(user, false)
        .await
        .into_iter()
        .find(|target| {
            target.device_id == device
                && target.mode.allows_shell()
                && target
                    .modules
                    .iter()
                    .any(|module| matches!(module.as_str(), "pty-systemd-v1" | "pty-conpty-v1"))
        })
        .and_then(|target| target.agent_instance)
        .filter(|id| Uuid::parse_str(id).is_ok())
}

pub async fn list(
    State(state): State<AppState>,
    Path(device): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to the console.");
    };
    if let Some(instance) = current_instance(&state, &user, &device).await {
        if let Err(err) = state
            .db
            .reconcile_pty(&user, &device, Some(&instance))
            .await
        {
            return db_error(err);
        }
    }
    match state.db.list_pty(&user, &device).await {
        Ok(sessions) => (StatusCode::OK, Json(json!({ "sessions": sessions }))),
        Err(err) => db_error(err),
    }
}

pub async fn create(
    State(state): State<AppState>,
    Path(device): Path<String>,
    headers: HeaderMap,
    Json(size): Json<Dimensions>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to the console.");
    };
    let Some(instance) = current_instance(&state, &user, &device).await else {
        return error(
            StatusCode::NOT_FOUND,
            "An updated Full-mode device with supervised PTY is required.",
        );
    };
    if let Err(err) = state
        .db
        .reconcile_pty(&user, &device, Some(&instance))
        .await
    {
        return db_error(err);
    }
    let id = Uuid::new_v4().to_string();
    match state.db.reserve_pty(&id, &user, &device, &instance).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::CONFLICT, "Terminal session limit reached."),
        Err(err) => return db_error(err),
    }
    let result = state
        .registry
        .invoke_on_device(
            &user,
            false,
            &device,
            "pty_session",
            json!({ "id": id, "action": "open", "agent_instance": instance, "rows": size.rows, "cols": size.cols }),
            20,
        )
        .await;
    match result {
        Ok((true, _)) => (StatusCode::CREATED, Json(json!({ "id": id }))),
        Ok((false, _)) => {
            if let Err(err) = state.db.close_pty(&id, &user).await {
                return db_error(err);
            }
            error(
                StatusCode::SERVICE_UNAVAILABLE,
                "Agent could not start a supervised terminal.",
            )
        }
        Err(_) => (
            StatusCode::ACCEPTED,
            Json(
                json!({ "id": id, "notice": "Session start could not be confirmed. Reattach to check its state." }),
            ),
        ),
    }
}

pub async fn control(
    State(state): State<AppState>,
    Path((device, id)): Path<(String, String)>,
    headers: HeaderMap,
    Json(action): Json<Action>,
) -> Response {
    let Some(user) = owner(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to the console.");
    };
    let Some(instance) = current_instance(&state, &user, &device).await else {
        return error(StatusCode::NOT_FOUND, "Terminal session unavailable.");
    };
    match state.db.owns_pty(&id, &user, &device, &instance).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::NOT_FOUND, "Terminal session unavailable."),
        Err(err) => return db_error(err),
    }
    let closing = matches!(action, Action::Close);
    let mut args = match action {
        Action::Read { cursor } => json!({ "id": id, "action": "read", "cursor": cursor }),
        Action::Write { text } if text.len() <= 4096 => {
            json!({ "id": id, "action": "write", "text": text })
        }
        Action::Resize { rows, cols } => {
            json!({ "id": id, "action": "resize", "rows": rows, "cols": cols })
        }
        Action::Close => json!({ "id": id, "action": "close" }),
        _ => return error(StatusCode::BAD_REQUEST, "Terminal input exceeds 4 KiB."),
    };
    args["agent_instance"] = json!(instance);
    match state
        .registry
        .invoke_on_device(&user, false, &device, "pty_session", args, 12)
        .await
    {
        Ok((true, state_value)) => {
            if closing {
                if let Err(err) = state.db.close_pty(&id, &user).await {
                    return db_error(err);
                }
            }
            (StatusCode::OK, Json(state_value))
        }
        _ => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Agent or terminal session is unavailable.",
        ),
    }
}
