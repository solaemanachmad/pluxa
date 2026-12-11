use crate::{
    auth::{self, AuthPrincipal},
    provider::{GitHub, Provider, RunState, SubmitOutcome, SubmitRequest},
    AppState,
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx_core::{query::query, query_scalar::query_scalar, row::Row};
use sqlx_postgres::PgRow;
use std::time::Duration;
use uuid::Uuid;

const MAX_IMPORT_BYTES: usize = 25 * 1024 * 1024;
type Response = (StatusCode, Json<Value>);

#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub id: String,
    #[serde(skip)]
    #[allow(dead_code)]
    pub user_id: String,
    pub provider: String,
    pub target: String,
    pub workflow: String,
    pub git_ref: String,
    pub revision: String,
    pub correlation_id: String,
    pub external_id: Option<String>,
    pub status: String,
    pub attempt: i16,
    pub poll_count: i16,
    pub cancel_requested: bool,
    pub error: Option<String>,
    pub next_poll_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub connection_id: Option<String>,
    pub accelerator: Option<String>,
    pub wandb_project: Option<String>,
    pub wandb_run_id: Option<String>,
    pub wandb_artifact_version: Option<String>,
    pub wandb_url: Option<String>,
    pub wandb_status: Option<String>,
    pub output_files: Option<Value>,
    pub dataset_sources: Option<Value>,
}

impl Run {
    pub fn from_row(row: PgRow) -> Self {
        Self {
            id: row.get("id"),
            user_id: row.get("user_id"),
            provider: row.get("provider"),
            target: row.get("target"),
            workflow: row.get("workflow"),
            git_ref: row.try_get("git_ref").unwrap_or_else(|_| "main".to_string()),
            revision: row.get("revision"),
            correlation_id: row.get("correlation_id"),
            external_id: row.get("external_id"),
            status: row.get("status"),
            attempt: row.get("attempt"),
            poll_count: row.try_get("poll_count").unwrap_or(0),
            cancel_requested: row.get("cancel_requested"),
            error: row.get("error"),
            next_poll_at: row.try_get("next_poll_at").unwrap_or_else(|_| row.get("created_at")),
            created_at: row.get("created_at"),
            finished_at: row.get("finished_at"),
            connection_id: row.try_get("connection_id").ok().flatten(),
            accelerator: row.try_get("accelerator").ok().flatten(),
            wandb_project: row.try_get("wandb_project").ok().flatten(),
            wandb_run_id: row.try_get("wandb_run_id").ok().flatten(),
            wandb_artifact_version: row.try_get("wandb_artifact_version").ok().flatten(),
            wandb_url: row.try_get("wandb_url").ok().flatten(),
            wandb_status: row.try_get("wandb_status").ok().flatten(),
            output_files: row.try_get("output_files").ok().flatten(),
            dataset_sources: row.try_get("dataset_sources").ok().flatten(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RunEvent {
    pub id: i64,
    pub status: String,
    pub detail: String,
    pub created_at: DateTime<Utc>,
}

fn default_ref() -> String {
    std::env::var("PLUXA_GITHUB_REF").unwrap_or_else(|_| "main".to_string())
}

#[derive(Deserialize)]
pub struct SubmitRun {
    provider: String,
    target: String,
    workflow: String,
    #[serde(default = "default_ref", rename = "ref")]
    git_ref: String,
    revision: String,
    idempotency_key: String,
}

#[derive(Deserialize)]
pub struct ImportArtifact {
    artifact_id: String,
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message })))
}

async fn principal(state: &AppState, headers: &HeaderMap) -> Option<AuthPrincipal> {
    let user = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (user.user_id != "system").then_some(user)
}

fn can_run(user: &AuthPrincipal) -> bool {
    if user.is_admin() {
        return true;
    }
    let allowed = std::env::var("PLUXA_GITHUB_USERS").unwrap_or_default();
    allowed
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|entry| entry.eq_ignore_ascii_case(&user.email) || entry == user.user_id)
}

fn request_hash(req: &SubmitRun) -> String {
    let mut h = Sha256::new();
    h.update(req.provider.as_bytes());
    h.update(b"\0");
    h.update(req.target.as_bytes());
    h.update(b"\0");
    h.update(req.workflow.as_bytes());
    h.update(b"\0");
    h.update(req.git_ref.as_bytes());
    h.update(b"\0");
    h.update(req.revision.as_bytes());
    format!("{:x}", h.finalize())
}

pub async fn submit(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SubmitRun>,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to submit a run.");
    };
    if !can_run(&user) {
        return error(
            StatusCode::FORBIDDEN,
            "Account is not authorized to execute provider runs.",
        );
    }
    if req.provider != "github" {
        return error(StatusCode::BAD_REQUEST, "Unsupported provider.");
    }
    if req.idempotency_key.is_empty() || req.idempotency_key.len() > 128 {
        return error(StatusCode::BAD_REQUEST, "Provide an idempotency key.");
    }
    let Some(gh) = GitHub::from_env() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "GitHub Actions provider is not configured.",
        );
    };
    let check = SubmitRequest {
        target: req.target.clone(),
        workflow: req.workflow.clone(),
        git_ref: req.git_ref.clone(),
        revision: req.revision.clone(),
        correlation: String::new(),
    };
    if let Err(err) = gh.validate(&check) {
        let msg = err.to_string();
        let code = if msg.contains("not allowed") {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::BAD_REQUEST
        };
        return error(code, &msg);
    }

    let hash = request_hash(&req);
    let id = Uuid::new_v4().to_string();
    let corr = format!("pluxa-{}", &id[..8]);

    let Ok(mut tx) = state.db.pool().begin().await else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Database unavailable.");
    };
    if query("SELECT pg_advisory_xact_lock(hashtextextended($1, 88123))")
        .bind(&user.user_id)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not admit run.");
    }

    if let Ok(Some(row)) = query("SELECT * FROM runs WHERE user_id = $1 AND idempotency_key = $2")
        .bind(&user.user_id)
        .bind(&req.idempotency_key)
        .fetch_optional(&mut *tx)
        .await
    {
        let existing_hash: String = row.get("request_hash");
        if existing_hash != hash {
            return error(
                StatusCode::CONFLICT,
                "Idempotency key was already used with different parameters.",
            );
        }
        return (StatusCode::ACCEPTED, Json(json!({ "run": Run::from_row(row) })));
    }

    let active: i64 = query_scalar(
        "SELECT COUNT(*) FROM runs WHERE user_id = $1 AND status IN ('queued', 'dispatching', 'reconciling', 'running', 'cancelling')",
    )
    .bind(&user.user_id)
    .fetch_one(&mut *tx)
    .await
    .unwrap_or(0);
    if active >= 16 {
        return error(StatusCode::CONFLICT, "Active provider run limit reached.");
    }

    let Ok(row) = query(
        "INSERT INTO runs (id, user_id, provider, target, workflow, git_ref, revision, idempotency_key, request_hash, correlation_id)
         VALUES ($1, $2, 'github', $3, $4, $5, $6, $7, $8, $9) RETURNING *",
    )
    .bind(&id)
    .bind(&user.user_id)
    .bind(&req.target)
    .bind(&req.workflow)
    .bind(&req.git_ref)
    .bind(&req.revision)
    .bind(&req.idempotency_key)
    .bind(&hash)
    .bind(&corr)
    .fetch_one(&mut *tx)
    .await
    else {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not save run.");
    };

    let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, 'queued', 'Admitted')")
        .bind(&id)
        .execute(&mut *tx)
        .await;
    if tx.commit().await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not commit run.");
    }
    (StatusCode::ACCEPTED, Json(json!({ "run": Run::from_row(row) })))
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view runs.");
    };
    let rows = query("SELECT * FROM runs WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50")
        .bind(&user.user_id)
        .fetch_all(state.db.pool())
        .await;
    match rows {
        Ok(rows) => {
            let runs: Vec<Run> = rows.into_iter().map(Run::from_row).collect();
            (StatusCode::OK, Json(json!({ "runs": runs })))
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Could not list runs."),
    }
}

/// Recent runs for MCP status checks. Kept here so `jobs_status` can expose
/// cloud runs without duplicating the query in the MCP dispatcher.
pub async fn list_recent_runs_for_user(
    state: &AppState,
    user_id: &str,
) -> std::result::Result<Vec<Run>, sqlx_core::error::Error> {
    let rows = query("SELECT * FROM runs WHERE user_id = $1 ORDER BY created_at DESC LIMIT 50")
        .bind(user_id)
        .fetch_all(state.db.pool())
        .await?;
    Ok(rows.into_iter().map(Run::from_row).collect())
}

pub async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view run details.");
    };
    let Ok(Some(row)) = query("SELECT * FROM runs WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&user.user_id)
        .fetch_optional(state.db.pool())
        .await
    else {
        return error(StatusCode::NOT_FOUND, "Run not found.");
    };
    let run = Run::from_row(row);
    let events = query(
        "SELECT id, status, detail, created_at FROM run_events WHERE run_id = $1 ORDER BY id ASC",
    )
    .bind(&id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| RunEvent {
        id: r.get("id"),
        status: r.get("status"),
        detail: r.get("detail"),
        created_at: r.get("created_at"),
    })
    .collect::<Vec<_>>();
    let imported = state
        .db
        .list_run_artifacts(&user.user_id, &id)
        .await
        .unwrap_or_default();
    let remote = match (run.external_id.as_deref(), GitHub::from_env()) {
        (Some(ext_id), Some(gh)) => gh.artifacts(&run.target, ext_id).await.unwrap_or_default(),
        _ => Vec::new(),
    };
    (
        StatusCode::OK,
        Json(json!({
            "run": run,
            "events": events,
            "artifacts": imported,
            "remote_artifacts": remote,
        })),
    )
}

pub async fn cancel(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to cancel a run.");
    };
    if !can_run(&user) {
        return error(StatusCode::FORBIDDEN, "Not authorized to cancel runs.");
    }
    let res: Option<String> = query_scalar(
        "UPDATE runs
         SET status = CASE WHEN status = 'queued' THEN 'cancelled'
                           WHEN status IN ('dispatching', 'reconciling', 'running') THEN 'cancelling'
                           ELSE status END,
             finished_at = CASE WHEN status = 'queued' THEN NOW() ELSE finished_at END,
             next_poll_at = NOW(),
             poll_count = 0,
             cancel_requested = TRUE
         WHERE id = $1 AND user_id = $2 AND status IN ('queued', 'dispatching', 'reconciling', 'running', 'cancelling')
         RETURNING status",
    )
    .bind(&id)
    .bind(&user.user_id)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();

    match res {
        Some(status) => {
            let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, 'Cancel requested')")
                .bind(&id)
                .bind(&status)
                .execute(state.db.pool())
                .await;
            (StatusCode::OK, Json(json!({ "id": id, "status": status })))
        }
        None => error(StatusCode::NOT_FOUND, "No cancellable run found."),
    }
}

pub async fn providers(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view providers.");
    };
    let mut list = match GitHub::from_env() {
        Some(gh) => vec![json!({
            "name": gh.name(),
            "enabled": true,
            "authorized": can_run(&user),
            "capabilities": gh.capabilities(),
        })],
        None => vec![json!({
            "name": "github",
            "enabled": false,
            "authorized": can_run(&user),
        })],
    };
    list.push(json!({
        "name": "kaggle",
        "enabled": true,
        "account_scoped": true,
        "authorized": true,
        "capabilities": {
            "version": "1",
            "cancel": false,
            "artifacts": true,
            "accelerators": ["cpu", "gpu", "tpu"],
            "wandb_artifacts": true,
        },
    }));
    (StatusCode::OK, Json(json!({ "providers": list })))
}

pub async fn artifacts(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view run artifacts.");
    };
    let Ok(Some(row)) = query("SELECT * FROM runs WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&user.user_id)
        .fetch_optional(state.db.pool())
        .await
    else {
        return error(StatusCode::NOT_FOUND, "Run not found.");
    };
    let run = Run::from_row(row);
    let imported = state
        .db
        .list_run_artifacts(&user.user_id, &id)
        .await
        .unwrap_or_default();
    let remote = match (run.external_id.as_deref(), GitHub::from_env()) {
        (Some(ext_id), Some(gh)) => match gh.artifacts(&run.target, ext_id).await {
            Ok(items) => items,
            Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
        },
        _ => Vec::new(),
    };
    (
        StatusCode::OK,
        Json(json!({ "artifacts": imported, "remote_artifacts": remote })),
    )
}

pub async fn import(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<ImportArtifact>,
) -> Response {
    let Some(user) = principal(&state, &headers).await else {
        return error(StatusCode::UNAUTHORIZED, "Sign in to import run artifacts.");
    };
    if !can_run(&user) {
        return error(StatusCode::FORBIDDEN, "Not authorized to import artifacts.");
    }
    let Ok(Some(row)) = query("SELECT * FROM runs WHERE id = $1 AND user_id = $2")
        .bind(&id)
        .bind(&user.user_id)
        .fetch_optional(state.db.pool())
        .await
    else {
        return error(StatusCode::NOT_FOUND, "Run not found.");
    };
    let run = Run::from_row(row);
    let Some(ext_id) = run.external_id.as_deref() else {
        return error(StatusCode::CONFLICT, "Run has no external execution ID.");
    };
    let Some(gh) = GitHub::from_env() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "GitHub Actions provider is not configured.",
        );
    };
    let items = match gh.artifacts(&run.target, ext_id).await {
        Ok(list) => list,
        Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
    };
    let Some(target) = items.into_iter().find(|a| a.id == input.artifact_id) else {
        return error(StatusCode::NOT_FOUND, "Remote artifact not found.");
    };
    if target.size < 0 || target.size as usize > MAX_IMPORT_BYTES {
        return error(
            StatusCode::BAD_REQUEST,
            "Remote artifact exceeds 25 MiB import limit.",
        );
    }
    let bytes = match gh.download(&target.url, MAX_IMPORT_BYTES).await {
        Ok(b) => b,
        Err(err) => return error(StatusCode::BAD_GATEWAY, &err.to_string()),
    };
    let safe_name = format!("{}.zip", target.name.replace(['/', '\\', ':'], "_"));
    let art_id = Uuid::new_v4().to_string();
    match state
        .db
        .import_run_artifact(&art_id, &user.user_id, &id, &safe_name, &bytes)
        .await
    {
        Ok(Some(artifact)) => (StatusCode::CREATED, Json(json!({ "artifact": artifact }))),
        Ok(None) => error(
            StatusCode::CONFLICT,
            "Artifact quota reached or artifact exceeds limit.",
        ),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not store imported artifact.",
        ),
    }
}

pub async fn worker(state: AppState) {
    let mut interval = tokio::time::interval(Duration::from_secs(2));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if GitHub::from_env().is_none() {
            continue;
        }
        if let Err(err) = step(&state).await {
            tracing::error!(%err, "Provider run worker error");
        }
    }
}

async fn recover_leases(state: &AppState) -> anyhow::Result<()> {
    let reconciled: Vec<String> = query_scalar(
        "UPDATE runs
         SET status = 'reconciling', lease_token = NULL, lease_until = NULL,
             next_poll_at = NOW() + INTERVAL '2 seconds'
         WHERE provider = 'github' AND status = 'dispatching' AND lease_until <= NOW()
         RETURNING id",
    )
    .fetch_all(state.db.pool())
    .await?;
    for id in reconciled {
        let _ = query(
            "INSERT INTO run_events (run_id, status, detail) VALUES ($1, 'reconciling', 'Reconciling after interrupted dispatch')",
        )
        .bind(&id)
        .execute(state.db.pool())
        .await;
    }

    let resumed: Vec<(String, String)> = query(
        "UPDATE runs
         SET lease_token = NULL, lease_until = NULL, next_poll_at = NOW()
         WHERE provider = 'github' AND status IN ('reconciling', 'running', 'cancelling') AND lease_until <= NOW()
         RETURNING id, status",
    )
    .fetch_all(state.db.pool())
    .await?
    .into_iter()
    .map(|r| (r.get("id"), r.get("status")))
    .collect();
    for (id, status) in resumed {
        let _ = query(
            "INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, 'Recovered after lease expiry')",
        )
        .bind(&id)
        .bind(&status)
        .execute(state.db.pool())
        .await;
    }
    Ok(())
}

async fn step(state: &AppState) -> anyhow::Result<()> {
    let Some(gh) = GitHub::from_env() else {
        return Ok(());
    };
    recover_leases(state).await?;

    let lease = Uuid::new_v4().to_string();
    let Some(row) = query(
        "UPDATE runs
         SET status = CASE WHEN status = 'queued' THEN 'dispatching' ELSE status END,
             attempt = CASE WHEN status = 'queued' THEN attempt + 1 ELSE attempt END,
             lease_token = $1,
             lease_until = NOW() + INTERVAL '30 seconds'
         WHERE id = (
             SELECT id FROM runs
             WHERE provider = 'github'
               AND status IN ('queued', 'reconciling', 'running', 'cancelling')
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
    let req = SubmitRequest {
        target: run.target.clone(),
        workflow: run.workflow.clone(),
        git_ref: run.git_ref.clone(),
        revision: run.revision.clone(),
        correlation: run.correlation_id.clone(),
    };

    if run.status == "dispatching" {
        match gh.submit(&req).await {
            Ok(SubmitOutcome::Accepted { external_id }) => {
                if let Some(ext) = external_id {
                    update_leased(state, &run.id, &lease, "running", Some(&ext), None, false, 3, false, Some("Dispatched")).await?;
                } else {
                    update_leased(state, &run.id, &lease, "reconciling", None, None, false, 2, true, Some("Accepted; awaiting run ID")).await?;
                }
            }
            Ok(SubmitOutcome::Ambiguous) => {
                update_leased(state, &run.id, &lease, "reconciling", None, None, false, 2, true, Some("Ambiguous dispatch; reconciling")).await?;
            }
            Ok(SubmitOutcome::Throttled) => {
                update_leased(state, &run.id, &lease, "queued", None, None, false, 10, false, Some("Provider throttled; retrying")).await?;
            }
            Ok(SubmitOutcome::Rejected(msg)) => {
                update_leased(state, &run.id, &lease, "failed", None, Some(&msg), true, 0, false, Some("Rejected by provider")).await?;
            }
            Err(err) => {
                update_leased(state, &run.id, &lease, "reconciling", None, Some(&err.to_string()), false, 4, true, Some("Dispatch error; reconciling")).await?;
            }
        }
        return Ok(());
    }

    if run.status == "reconciling" {
        match gh.reconcile(&req).await {
            Ok(Some((ext, RunState::Completed))) => {
                update_leased(state, &run.id, &lease, "completed", Some(&ext), None, true, 0, false, Some("Reconciled completed")).await?;
            }
            Ok(Some((ext, RunState::Failed))) => {
                update_leased(state, &run.id, &lease, "failed", Some(&ext), Some("Workflow failed"), true, 0, false, Some("Reconciled failed")).await?;
            }
            Ok(Some((ext, RunState::Cancelled))) => {
                update_leased(state, &run.id, &lease, "cancelled", Some(&ext), None, true, 0, false, Some("Reconciled cancelled")).await?;
            }
            Ok(Some((ext, RunState::Queued | RunState::Running))) => {
                let next = if run.cancel_requested { "cancelling" } else { "running" };
                update_leased(state, &run.id, &lease, next, Some(&ext), None, false, 3, false, Some("Reconciled external run")).await?;
            }
            Ok(None) | Err(_) => {
                if run.poll_count >= 6 {
                    update_leased(state, &run.id, &lease, "unknown", None, Some("Run ID not found within reconcile window"), true, 0, false, Some("Unresolved after reconcile")).await?;
                } else {
                    let delay = 2_i32 << (run.poll_count.clamp(0, 4) as u32);
                    update_leased(state, &run.id, &lease, "reconciling", None, None, false, delay, true, None).await?;
                }
            }
        }
        return Ok(());
    }

    let Some(ext_id) = run.external_id.as_deref() else {
        update_leased(state, &run.id, &lease, "reconciling", None, None, false, 2, true, Some("Missing external ID; reconciling")).await?;
        return Ok(());
    };

    if run.cancel_requested && run.poll_count == 0 {
        let _ = gh.cancel(&run.target, ext_id).await;
    }

    match gh.status(&run.target, ext_id, &run.revision).await {
        Ok(RunState::Completed) => {
            update_leased(state, &run.id, &lease, "completed", Some(ext_id), None, true, 0, false, Some("Completed")).await?;
        }
        Ok(RunState::Failed) => {
            update_leased(state, &run.id, &lease, "failed", Some(ext_id), Some("Workflow failed"), true, 0, false, Some("Failed")).await?;
        }
        Ok(RunState::Cancelled) => {
            update_leased(state, &run.id, &lease, "cancelled", Some(ext_id), None, true, 0, false, Some("Confirmed cancelled")).await?;
        }
        Ok(RunState::Queued | RunState::Running) => {
            let next = if run.cancel_requested { "cancelling" } else { "running" };
            let delay = if run.cancel_requested {
                3 * (1 + i32::from(run.poll_count.clamp(0, 3)))
            } else {
                3 * (1 + i32::from(run.poll_count.clamp(0, 4)))
            };
            update_leased(state, &run.id, &lease, next, Some(ext_id), None, false, delay, true, None).await?;
        }
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("does not match pinned revision") {
                update_leased(state, &run.id, &lease, "unknown", Some(ext_id), Some(&msg), true, 0, false, Some("Revision mismatch")).await?;
            } else {
                let delay = 5 * (1 + i32::from(run.poll_count.clamp(0, 4)));
                update_leased(state, &run.id, &lease, &run.status, Some(ext_id), None, false, delay, true, None).await?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn update_leased(
    state: &AppState,
    id: &str,
    lease: &str,
    status: &str,
    external_id: Option<&str>,
    err: Option<&str>,
    done: bool,
    delay_secs: i32,
    bump_poll: bool,
    event_detail: Option<&str>,
) -> anyhow::Result<()> {
    let rows = query(
        "UPDATE runs
         SET status = $3,
             external_id = COALESCE($4, external_id),
             error = $5,
             finished_at = CASE WHEN $6 THEN NOW() ELSE NULL END,
             next_poll_at = NOW() + ($7 * INTERVAL '1 second'),
             poll_count = CASE WHEN $8 THEN poll_count + 1 ELSE 0 END,
             lease_token = NULL,
             lease_until = NULL
         WHERE id = $1 AND lease_token = $2 AND lease_until > NOW()",
    )
    .bind(id)
    .bind(lease)
    .bind(status)
    .bind(external_id)
    .bind(err)
    .bind(done)
    .bind(delay_secs)
    .bind(bump_poll)
    .execute(state.db.pool())
    .await?
    .rows_affected();
    if rows == 1 {
        if let Some(detail) = event_detail {
            let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(status)
                .bind(detail)
                .execute(state.db.pool())
                .await;
        }
    }
    Ok(())
}
