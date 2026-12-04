use crate::{
    auth,
    provider::{GitHub, Provider, RunState, SubmitOutcome, SubmitRequest},
    AppState,
};
use sqlx_core::{query::query, query_scalar::query_scalar, row::Row};
use sqlx_postgres::PgRow;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;
use uuid::Uuid;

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
    pub revision: String,
    pub correlation_id: String,
    pub external_id: Option<String>,
    pub status: String,
    pub attempt: i16,
    pub cancel_requested: bool,
    pub error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl Run {
    fn from_row(row: PgRow) -> Self {
        Self {
            id: row.get("id"),
            user_id: row.get("user_id"),
            provider: row.get("provider"),
            target: row.get("target"),
            workflow: row.get("workflow"),
            revision: row.get("revision"),
            correlation_id: row.get("correlation_id"),
            external_id: row.get("external_id"),
            status: row.get("status"),
            attempt: row.get("attempt"),
            cancel_requested: row.get("cancel_requested"),
            error: row.get("error"),
            created_at: row.get("created_at"),
            finished_at: row.get("finished_at"),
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

#[derive(Deserialize)]
pub struct SubmitRun {
    provider: String,
    target: String,
    workflow: String,
    revision: String,
    idempotency_key: String,
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message })))
}

async fn principal(state: &AppState, headers: &HeaderMap) -> Option<String> {
    let user = auth::resolve_principal(headers, &state.db, &state.config.master_token).await?;
    (user.user_id != "system").then_some(user.user_id)
}

fn request_hash(req: &SubmitRun) -> String {
    let mut h = Sha256::new();
    h.update(req.provider.as_bytes());
    h.update(b"\0");
    h.update(req.target.as_bytes());
    h.update(b"\0");
    h.update(req.workflow.as_bytes());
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
        .bind(&user)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "Could not admit run.");
    }

    if let Ok(Some(row)) = query("SELECT * FROM runs WHERE user_id = $1 AND idempotency_key = $2")
        .bind(&user)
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
        "SELECT COUNT(*) FROM runs WHERE user_id = $1 AND status IN ('queued', 'dispatching', 'running', 'cancelling')",
    )
    .bind(&user)
    .fetch_one(&mut *tx)
    .await
    .unwrap_or(0);
    if active >= 16 {
        return error(StatusCode::CONFLICT, "Active provider run limit reached.");
    }

    let Ok(row) = query(
        "INSERT INTO runs (id, user_id, provider, target, workflow, revision, idempotency_key, request_hash, correlation_id)
         VALUES ($1, $2, 'github', $3, $4, $5, $6, $7, $8) RETURNING *",
    )
    .bind(&id)
    .bind(&user)
    .bind(&req.target)
    .bind(&req.workflow)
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
        .bind(&user)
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
        .bind(&user)
        .fetch_optional(state.db.pool())
        .await
    else {
        return error(StatusCode::NOT_FOUND, "Run not found.");
    };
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
    (
        StatusCode::OK,
        Json(json!({ "run": Run::from_row(row), "events": events })),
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
    let res: Option<String> = query_scalar(
        "UPDATE runs
         SET status = CASE WHEN status = 'queued' THEN 'cancelled'
                           WHEN status IN ('dispatching', 'running') THEN 'cancelling'
                           ELSE status END,
             finished_at = CASE WHEN status = 'queued' THEN NOW() ELSE finished_at END,
             cancel_requested = TRUE
         WHERE id = $1 AND user_id = $2 AND status IN ('queued', 'dispatching', 'running', 'cancelling')
         RETURNING status",
    )
    .bind(&id)
    .bind(&user)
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
    if principal(&state, &headers).await.is_none() {
        return error(StatusCode::UNAUTHORIZED, "Sign in to view providers.");
    }
    let list = match GitHub::from_env() {
        Some(gh) => vec![json!({
            "name": gh.name(),
            "enabled": true,
            "capabilities": gh.capabilities(),
        })],
        None => vec![json!({
            "name": "github",
            "enabled": false,
        })],
    };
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
        .bind(&user)
        .fetch_optional(state.db.pool())
        .await
    else {
        return error(StatusCode::NOT_FOUND, "Run not found.");
    };
    let run = Run::from_row(row);
    let Some(ext_id) = run.external_id.as_deref() else {
        return (StatusCode::OK, Json(json!({ "artifacts": [] })));
    };
    let Some(gh) = GitHub::from_env() else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "GitHub Actions provider is not configured.",
        );
    };
    match gh.artifacts(&run.target, ext_id).await {
        Ok(items) => (StatusCode::OK, Json(json!({ "artifacts": items }))),
        Err(err) => error(StatusCode::BAD_GATEWAY, &err.to_string()),
    }
}

pub async fn worker(state: AppState) {
    let mut interval = tokio::time::interval(Duration::from_secs(3));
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

async fn step(state: &AppState) -> anyhow::Result<()> {
    let Some(gh) = GitHub::from_env() else {
        return Ok(());
    };
    let expired: Vec<String> = query_scalar(
        "UPDATE runs
         SET status = 'unknown', finished_at = NOW(), lease_token = NULL, lease_until = NULL,
             error = 'Lease expired before provider confirmation'
         WHERE status IN ('dispatching', 'running', 'cancelling') AND lease_until <= NOW()
         RETURNING id",
    )
    .fetch_all(state.db.pool())
    .await?;
    for id in expired {
        let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, 'unknown', 'Lease expired')")
            .bind(&id)
            .execute(state.db.pool())
            .await;
    }

    let lease = Uuid::new_v4().to_string();
    let Some(row) = query(
        "UPDATE runs
         SET status = CASE WHEN status = 'queued' THEN 'dispatching' ELSE status END,
             attempt = CASE WHEN status = 'queued' THEN attempt + 1 ELSE attempt END,
             lease_token = $1,
             lease_until = NOW() + INTERVAL '30 seconds'
         WHERE id = (
             SELECT id FROM runs
             WHERE (status = 'queued' OR (status IN ('running', 'cancelling') AND lease_until IS NULL))
             ORDER BY created_at ASC LIMIT 1 FOR UPDATE SKIP LOCKED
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
        revision: run.revision.clone(),
        correlation: run.correlation_id.clone(),
    };

    if run.status == "dispatching" {
        match gh.submit(&req).await {
            Ok(SubmitOutcome::Accepted { external_id }) => {
                let ext = match external_id {
                    Some(id) => Some(id),
                    None => gh.reconcile(&req).await.ok().flatten().map(|(id, _)| id),
                };
                update_leased(state, &run.id, &lease, "running", ext.as_deref(), None, false, "Dispatched").await?;
            }
            Ok(SubmitOutcome::Ambiguous) => {
                if let Ok(Some((ext, _))) = gh.reconcile(&req).await {
                    update_leased(state, &run.id, &lease, "running", Some(&ext), None, false, "Reconciled after ambiguous response").await?;
                } else {
                    update_leased(state, &run.id, &lease, "unknown", None, Some("Ambiguous dispatch outcome"), true, "Unresolved dispatch").await?;
                }
            }
            Ok(SubmitOutcome::Throttled) => {
                release_lease(state, &run.id, &lease, "queued", "Provider throttled; retrying").await?;
            }
            Ok(SubmitOutcome::Rejected(msg)) => {
                update_leased(state, &run.id, &lease, "failed", None, Some(&msg), true, "Rejected by provider").await?;
            }
            Err(err) => {
                update_leased(state, &run.id, &lease, "unknown", None, Some(&err.to_string()), true, "Dispatch error").await?;
            }
        }
        return Ok(());
    }

    let Some(ext_id) = run.external_id.as_deref() else {
        update_leased(state, &run.id, &lease, "unknown", None, Some("Missing external run ID"), true, "Missing external ID").await?;
        return Ok(());
    };

    if run.cancel_requested {
        let _ = gh.cancel(&run.target, ext_id).await;
    }

    match gh.status(&run.target, ext_id).await {
        Ok(RunState::Completed) => {
            update_leased(state, &run.id, &lease, "completed", Some(ext_id), None, true, "Completed").await?;
        }
        Ok(RunState::Failed) => {
            update_leased(state, &run.id, &lease, "failed", Some(ext_id), Some("Workflow failed"), true, "Failed").await?;
        }
        Ok(RunState::Cancelled) => {
            update_leased(state, &run.id, &lease, "cancelled", Some(ext_id), None, true, "Confirmed cancelled").await?;
        }
        Ok(RunState::Queued | RunState::Running) => {
            let next = if run.cancel_requested { "cancelling" } else { "running" };
            release_lease(state, &run.id, &lease, next, "Polling").await?;
        }
        Err(_) => {
            release_lease(state, &run.id, &lease, &run.status, "Transient status error").await?;
        }
    }
    Ok(())
}

async fn update_leased(
    state: &AppState,
    id: &str,
    lease: &str,
    status: &str,
    external_id: Option<&str>,
    err: Option<&str>,
    done: bool,
    detail: &str,
) -> anyhow::Result<()> {
    let rows = query(
        "UPDATE runs
         SET status = $3,
             external_id = COALESCE($4, external_id),
             error = $5,
             finished_at = CASE WHEN $6 THEN NOW() ELSE NULL END,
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
    .execute(state.db.pool())
    .await?
    .rows_affected();
    if rows == 1 {
        let _ = query("INSERT INTO run_events (run_id, status, detail) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(status)
            .bind(detail)
            .execute(state.db.pool())
            .await;
    }
    Ok(())
}

async fn release_lease(
    state: &AppState,
    id: &str,
    lease: &str,
    status: &str,
    detail: &str,
) -> anyhow::Result<()> {
    update_leased(state, id, lease, status, None, None, false, detail).await
}
