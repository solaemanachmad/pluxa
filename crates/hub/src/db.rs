use crate::shield::token_hash;
use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx_core::{query::query, query_scalar::query_scalar, row::Row};
use sqlx_postgres::{PgPool, PgPoolOptions, PgRow};
use uuid::Uuid;

#[path = "db_artifacts.rs"]
mod artifacts;
pub(crate) use artifacts::Mutation as ArtifactMutation;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub email: String,
    pub username: String,
    #[serde(skip_serializing)]
    pub password_hash: String,
    pub role: String,
    #[serde(skip_serializing)]
    pub totp_secret: Option<String>,
    pub totp_enabled: bool,
    pub email_verified: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub label: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDevice {
    pub device_id: String,
    pub name: String,
    pub user_id: String,
    pub os: String,
    pub mode: String,
    pub revoked: bool,
    pub created_at: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    pub user_id: String,
    pub device_id: String,
    pub tool: String,
    pub ok: bool,
    pub duration_ms: i32,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionRow {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub endpoint: String,
    pub health_url: String,
    #[serde(skip_serializing)]
    pub token: String,
    pub has_token: bool,
    pub enabled: bool,
    pub admin_only: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct OAuthCodeRecord {
    pub code: String,
    pub client_id: String,
    pub user_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub code_challenge_method: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct TerminalJob {
    id: String,
    status: String,
    exit_code: Option<i32>,
    started_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct DeviceJob {
    pub id: String,
    #[serde(skip)]
    pub user_id: String,
    pub device_id: String,
    pub kind: String,
    pub status: String,
    pub progress: i16,
    pub stage: String,
    pub priority: i16,
    pub delay_seconds: i32,
    pub attempt: i16,
    pub available_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub result: Option<Value>,
}

impl DeviceJob {
    fn from_row(row: PgRow) -> Self {
        let stored_status: String = row.get("status");
        let attempt: i16 = row.get("attempt");
        let status = match stored_status.as_str() {
            "running" if row.get::<bool, _>("cancel_requested") => "cancelling".to_string(),
            "queued" if attempt > 0 => "retrying".to_string(),
            _ => stored_status,
        };
        Self {
            id: row.get("id"),
            user_id: row.get("user_id"),
            device_id: row.get("device_id"),
            kind: row.get("kind"),
            status,
            progress: row.get("progress"),
            stage: row.get("stage"),
            priority: row.get("priority"),
            delay_seconds: row.get("delay_seconds"),
            available_at: row.get("available_at"),
            attempt,
            created_at: row.get("created_at"),
            finished_at: row.get("finished_at"),
            result: row.get("result"),
        }
    }
}

#[derive(Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn connect(database_url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url)
            .await?;

        let db = Self { pool };
        db.migrate().await?;
        Ok(db)
    }

    async fn migrate(&self) -> Result<()> {
        let stmts = [
            r#"CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                email TEXT UNIQUE NOT NULL,
                password_hash TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'user',
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"CREATE TABLE IF NOT EXISTS kaggle_connections (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                label TEXT NOT NULL,
                notebook TEXT NOT NULL,
                sealed_token BYTEA NOT NULL,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                checked_at TIMESTAMPTZ,
                UNIQUE (user_id, label)
            )"#,
            r#"CREATE TABLE IF NOT EXISTS sessions (
                token TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                label TEXT NOT NULL DEFAULT 'web',
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                expires_at TIMESTAMPTZ NOT NULL
            )"#,
            r#"CREATE TABLE IF NOT EXISTS devices (
                token TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                device_id TEXT NOT NULL,
                os TEXT NOT NULL,
                mode TEXT NOT NULL,
                revoked BOOLEAN NOT NULL DEFAULT FALSE,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                last_seen TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"ALTER TABLE devices ADD COLUMN IF NOT EXISTS stop_acked_at TIMESTAMPTZ"#,
            r#"CREATE TABLE IF NOT EXISTS oauth_clients (
                client_id TEXT PRIMARY KEY,
                client_name TEXT NOT NULL,
                redirect_uris JSONB NOT NULL,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"CREATE TABLE IF NOT EXISTS oauth_codes (
                code TEXT PRIMARY KEY,
                client_id TEXT NOT NULL,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                redirect_uri TEXT NOT NULL,
                code_challenge TEXT NOT NULL,
                code_challenge_method TEXT NOT NULL DEFAULT 'S256',
                expires_at TIMESTAMPTZ NOT NULL
            )"#,
            r#"CREATE TABLE IF NOT EXISTS artifacts (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                size BIGINT NOT NULL CHECK (size BETWEEN 0 AND 26214400),
                received BIGINT NOT NULL DEFAULT 0 CHECK (received >= 0 AND received <= size),
                sha256 TEXT NOT NULL,
                completed BOOLEAN NOT NULL DEFAULT FALSE,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                expires_at TIMESTAMPTZ NOT NULL DEFAULT NOW() + INTERVAL '1 day'
            )"#,
            r#"CREATE TABLE IF NOT EXISTS artifact_chunks (
                artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
                byte_offset BIGINT NOT NULL CHECK (byte_offset >= 0),
                data BYTEA NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 1048576),
                PRIMARY KEY (artifact_id, byte_offset)
            )"#,
            r#"CREATE INDEX IF NOT EXISTS artifacts_owner ON artifacts (user_id, created_at DESC)"#,
            r#"CREATE INDEX IF NOT EXISTS artifacts_expiry ON artifacts (expires_at)"#,
            r#"ALTER TABLE artifacts ADD COLUMN IF NOT EXISTS state TEXT NOT NULL DEFAULT 'pending'"#,
            r#"ALTER TABLE artifacts ADD COLUMN IF NOT EXISTS ttl INTEGER NOT NULL DEFAULT 168"#,
            r#"ALTER TABLE artifacts ADD COLUMN IF NOT EXISTS source TEXT"#,
            r#"ALTER TABLE artifacts ADD COLUMN IF NOT EXISTS instance TEXT"#,
            r#"CREATE TABLE IF NOT EXISTS device_jobs (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                device_id TEXT NOT NULL,
                idempotency_key TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'queued'
                    CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled', 'interrupted')),
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                finished_at TIMESTAMPTZ,
                lease_until TIMESTAMPTZ,
                result JSONB,
                UNIQUE (user_id, idempotency_key)
            )"#,
            r#"ALTER TABLE artifacts ADD COLUMN IF NOT EXISTS job_id TEXT
               REFERENCES device_jobs(id) ON DELETE SET NULL"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS priority SMALLINT NOT NULL DEFAULT 0"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS delay_seconds INTEGER NOT NULL DEFAULT 0"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS available_at TIMESTAMPTZ NOT NULL DEFAULT NOW()"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS attempt SMALLINT NOT NULL DEFAULT 0"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS cancel_requested BOOLEAN NOT NULL DEFAULT FALSE"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS kind TEXT NOT NULL DEFAULT 'inspect'"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS progress SMALLINT NOT NULL DEFAULT 0"#,
            r#"ALTER TABLE device_jobs ADD COLUMN IF NOT EXISTS stage TEXT NOT NULL DEFAULT 'queued'"#,
            r#"CREATE INDEX IF NOT EXISTS device_jobs_available ON device_jobs (available_at, priority DESC, created_at)
               WHERE status = 'queued'"#,
            r#"CREATE INDEX IF NOT EXISTS device_jobs_queue ON device_jobs (created_at, id)
               WHERE status = 'queued'"#,
            r#"CREATE INDEX IF NOT EXISTS device_jobs_user ON device_jobs (user_id, created_at DESC)"#,
            r#"CREATE TABLE IF NOT EXISTS pty_sessions (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                device_id TEXT NOT NULL,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                closed_at TIMESTAMPTZ
            )"#,
            r#"ALTER TABLE pty_sessions ADD COLUMN IF NOT EXISTS agent_instance TEXT"#,
            r#"CREATE INDEX IF NOT EXISTS pty_sessions_owner ON pty_sessions (user_id, device_id, created_at DESC)"#,
            r#"CREATE TABLE IF NOT EXISTS terminal_jobs (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                device_id TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed', 'interrupted')),
                exit_code INTEGER,
                started_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                finished_at TIMESTAMPTZ
            )"#,
            r#"CREATE UNIQUE INDEX IF NOT EXISTS terminal_jobs_active
               ON terminal_jobs (user_id, device_id) WHERE status = 'running'"#,
            r#"CREATE INDEX IF NOT EXISTS terminal_jobs_history
               ON terminal_jobs (user_id, device_id, started_at DESC)"#,
            r#"CREATE TABLE IF NOT EXISTS runs (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                provider TEXT NOT NULL,
                target TEXT NOT NULL,
                workflow TEXT NOT NULL,
                revision TEXT NOT NULL,
                idempotency_key TEXT NOT NULL,
                request_hash TEXT NOT NULL,
                correlation_id TEXT NOT NULL,
                external_id TEXT,
                status TEXT NOT NULL DEFAULT 'queued'
                    CHECK (status IN ('queued', 'dispatching', 'running', 'cancelling', 'completed', 'failed', 'cancelled', 'unknown')),
                lease_token TEXT,
                lease_until TIMESTAMPTZ,
                attempt SMALLINT NOT NULL DEFAULT 0,
                cancel_requested BOOLEAN NOT NULL DEFAULT FALSE,
                error TEXT,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                finished_at TIMESTAMPTZ,
                UNIQUE (user_id, idempotency_key)
            )"#,
            r#"CREATE INDEX IF NOT EXISTS runs_owner ON runs (user_id, created_at DESC)"#,
            r#"CREATE INDEX IF NOT EXISTS runs_active ON runs (status, lease_until)
               WHERE status IN ('queued', 'dispatching', 'running', 'cancelling')"#,
            r#"CREATE TABLE IF NOT EXISTS run_events (
                id BIGSERIAL PRIMARY KEY,
                run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
                status TEXT NOT NULL,
                detail TEXT NOT NULL DEFAULT '',
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"CREATE INDEX IF NOT EXISTS run_events_run ON run_events (run_id, id)"#,
            r#"ALTER TABLE runs DROP CONSTRAINT IF EXISTS runs_status_check"#,
            r#"ALTER TABLE runs ADD CONSTRAINT runs_status_check
               CHECK (status IN ('queued', 'dispatching', 'reconciling', 'running', 'cancelling', 'completed', 'failed', 'cancelled', 'unknown'))"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS next_poll_at TIMESTAMPTZ NOT NULL DEFAULT NOW()"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS poll_count SMALLINT NOT NULL DEFAULT 0"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS git_ref TEXT NOT NULL DEFAULT 'main'"#,
            r#"CREATE INDEX IF NOT EXISTS runs_poll ON runs (next_poll_at, created_at)
               WHERE status IN ('queued', 'reconciling', 'running', 'cancelling')"#,
            r#"ALTER TABLE artifacts ADD COLUMN IF NOT EXISTS run_id TEXT REFERENCES runs(id) ON DELETE SET NULL"#,
            r#"CREATE TABLE IF NOT EXISTS audit_logs (
                id BIGSERIAL PRIMARY KEY,
                user_id TEXT NOT NULL,
                device_id TEXT NOT NULL,
                tool TEXT NOT NULL,
                ok BOOLEAN NOT NULL,
                duration_ms INTEGER NOT NULL,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"ALTER TABLE users ADD COLUMN IF NOT EXISTS username TEXT NOT NULL DEFAULT ''"#,
            r#"ALTER TABLE users ADD COLUMN IF NOT EXISTS totp_secret TEXT"#,
            r#"ALTER TABLE users ADD COLUMN IF NOT EXISTS totp_enabled BOOLEAN NOT NULL DEFAULT FALSE"#,
            r#"ALTER TABLE users ADD COLUMN IF NOT EXISTS email_verified BOOLEAN NOT NULL DEFAULT FALSE"#,
            r#"ALTER TABLE users ADD COLUMN IF NOT EXISTS otp_hash TEXT"#,
            r#"ALTER TABLE users ADD COLUMN IF NOT EXISTS otp_expires TIMESTAMPTZ"#,
            r#"ALTER TABLE devices ADD COLUMN IF NOT EXISTS name TEXT NOT NULL DEFAULT ''"#,
            r#"CREATE TABLE IF NOT EXISTS extensions (
                id TEXT PRIMARY KEY,
                slug TEXT UNIQUE NOT NULL,
                name TEXT NOT NULL,
                endpoint TEXT NOT NULL,
                health_url TEXT NOT NULL DEFAULT '',
                token TEXT NOT NULL DEFAULT '',
                enabled BOOLEAN NOT NULL DEFAULT FALSE,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"ALTER TABLE extensions ADD COLUMN IF NOT EXISTS admin_only BOOLEAN NOT NULL DEFAULT FALSE"#,
            r#"UPDATE extensions SET admin_only = TRUE WHERE slug = 'kaggle' AND NOT admin_only"#,
            r#"INSERT INTO extensions (id, slug, name, endpoint, health_url, enabled)
               VALUES ('ext_research', 'research', 'Research', 'http://pluxa-research:8000/mcp', 'http://pluxa-research:8000/health', FALSE)
               ON CONFLICT (slug) DO NOTHING"#,
            r#"INSERT INTO extensions (id, slug, name, endpoint, health_url, enabled, admin_only)
               VALUES ('ext_browser', 'pw', 'Playwright Browser', 'http://pluxa-browser:8931/mcp', 'http://pluxa-browser:8931/mcp', TRUE, TRUE)
               ON CONFLICT (slug) DO NOTHING"#,
            r#"UPDATE extensions
               SET endpoint = 'http://pluxa-research:8000/mcp', health_url = 'http://pluxa-research:8000/health'
               WHERE slug = 'research' AND endpoint = 'http://hub:8000/mcp'"#,
            r#"ALTER TABLE kaggle_connections ADD COLUMN IF NOT EXISTS kaggle_username TEXT NOT NULL DEFAULT ''"#,
            r#"ALTER TABLE kaggle_connections ADD COLUMN IF NOT EXISTS key_version INTEGER NOT NULL DEFAULT 1"#,
            r#"ALTER TABLE kaggle_connections ADD COLUMN IF NOT EXISTS favorite_notebooks JSONB NOT NULL DEFAULT '[]'::jsonb"#,
            r#"ALTER TABLE kaggle_connections ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()"#,
            r#"CREATE TABLE IF NOT EXISTS kaggle_approvals (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                connection_id TEXT NOT NULL REFERENCES kaggle_connections(id) ON DELETE CASCADE,
                action TEXT NOT NULL,
                target TEXT NOT NULL,
                source_repo TEXT NOT NULL DEFAULT '',
                source_path TEXT NOT NULL DEFAULT '',
                revision TEXT NOT NULL,
                accelerator TEXT NOT NULL,
                expires_at TIMESTAMPTZ NOT NULL,
                consumed_at TIMESTAMPTZ,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS connection_id TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS accelerator TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS wandb_project TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS wandb_run_id TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS wandb_artifact_version TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS wandb_url TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS wandb_status TEXT"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS output_files JSONB"#,
            r#"ALTER TABLE runs ADD COLUMN IF NOT EXISTS dataset_sources JSONB"#,
            r#"ALTER TABLE kaggle_approvals ADD COLUMN IF NOT EXISTS dataset_sources JSONB"#,
            r#"CREATE TABLE IF NOT EXISTS github_connections (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                label TEXT NOT NULL,
                github_username TEXT NOT NULL,
                sealed_token BYTEA NOT NULL,
                checked_at TIMESTAMPTZ,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                UNIQUE (user_id, label)
            )"#,
            r#"CREATE INDEX IF NOT EXISTS idx_github_connections_user ON github_connections (user_id, created_at DESC)"#,
            r#"CREATE TABLE IF NOT EXISTS agent_skills (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                slug TEXT NOT NULL,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                content TEXT NOT NULL,
                enabled BOOLEAN NOT NULL DEFAULT TRUE,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                UNIQUE (user_id, slug)
            )"#,
            r#"CREATE INDEX IF NOT EXISTS idx_agent_skills_user ON agent_skills (user_id, slug ASC)"#,
            r#"CREATE TABLE IF NOT EXISTS ai_connections (
                id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                label TEXT NOT NULL,
                provider TEXT NOT NULL,
                base_url TEXT NOT NULL,
                sealed_key BYTEA NOT NULL,
                default_model TEXT NOT NULL DEFAULT '',
                embed_model TEXT NOT NULL DEFAULT '',
                role TEXT NOT NULL DEFAULT 'both',
                priority INTEGER NOT NULL DEFAULT 100,
                enabled BOOLEAN NOT NULL DEFAULT TRUE,
                last_status TEXT NOT NULL DEFAULT '',
                checked_at TIMESTAMPTZ,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
                UNIQUE (user_id, label)
            )"#,
            r#"CREATE INDEX IF NOT EXISTS idx_ai_connections_user ON ai_connections (user_id, priority ASC, created_at ASC)"#,
        ];

        let mut transaction = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(735214962)")
            .execute(&mut *transaction)
            .await?;
        for sql in stmts {
            query(sql).execute(&mut *transaction).await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn submit_device_job(
        &self,
        id: &str,
        user: &str,
        device: &str,
        key: &str,
        kind: &str,
        priority: i16,
        delay_seconds: i32,
    ) -> Result<Option<DeviceJob>> {
        let mut tx = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(hashtextextended($1, 17943))")
            .bind(user).execute(&mut *tx).await?;
        let previous = query("SELECT * FROM device_jobs WHERE user_id = $1 AND idempotency_key = $2")
            .bind(user).bind(key).fetch_optional(&mut *tx).await?;
        if let Some(row) = previous {
            let job = DeviceJob::from_row(row);
            return Ok((job.device_id == device
                && job.kind == kind
                && job.priority == priority
                && job.delay_seconds == delay_seconds)
                .then_some(job));
        }
        let active: i64 = query_scalar("SELECT COUNT(*) FROM device_jobs
            WHERE user_id = $1 AND status IN ('queued', 'running')")
            .bind(user).fetch_one(&mut *tx).await?;
        if active >= 16 {
            return Ok(None);
        }
        let job = query("INSERT INTO device_jobs (id, user_id, device_id, idempotency_key, kind, priority, delay_seconds, available_at)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, NOW() + $7 * INTERVAL '1 second') RETURNING *")
            .bind(id).bind(user).bind(device).bind(key).bind(kind).bind(priority).bind(delay_seconds)
            .fetch_one(&mut *tx).await?;
        tx.commit().await?;
        Ok(Some(DeviceJob::from_row(job)))
    }

    pub async fn list_device_jobs(&self, user: &str) -> Result<Vec<DeviceJob>> {
        let rows = query("SELECT * FROM device_jobs WHERE user_id = $1 ORDER BY created_at DESC, id DESC LIMIT 50")
            .bind(user).fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(DeviceJob::from_row).collect())
    }

    pub async fn claim_device_job(&self) -> Result<Option<DeviceJob>> {
        query("UPDATE device_jobs SET status = 'interrupted', stage = 'interrupted', finished_at = NOW(), lease_until = NULL
               WHERE status = 'running' AND lease_until <= NOW()")
            .execute(&self.pool).await?;
        let row = query("UPDATE device_jobs SET status = 'running', progress = 10, stage = 'inspecting', attempt = attempt + 1, lease_until = NOW() + INTERVAL '30 seconds'
                         WHERE id = (SELECT id FROM device_jobs WHERE status = 'queued' AND available_at <= NOW()
                                     ORDER BY priority DESC, available_at, created_at, id FOR UPDATE SKIP LOCKED LIMIT 1)
                         RETURNING *")
            .fetch_optional(&self.pool).await?;
        Ok(row.map(DeviceJob::from_row))
    }

    pub async fn renew_job(&self, id: &str, progress: i16, stage: &str) -> Result<bool> {
        let active: Option<bool> = query_scalar(
            "UPDATE device_jobs
             SET progress = LEAST(100, GREATEST(progress, $2)),
                 stage = $3,
                 lease_until = NOW() + INTERVAL '30 seconds'
             WHERE id = $1 AND status = 'running' AND lease_until > NOW()
             RETURNING NOT cancel_requested",
        )
        .bind(id)
        .bind(progress)
        .bind(stage)
        .fetch_optional(&self.pool)
        .await?;
        Ok(active.unwrap_or(false))
    }

    pub async fn finish_device_job(&self, id: &str, status: &str, result: Option<Value>) -> Result<()> {
        query("UPDATE device_jobs
               SET status = CASE
                       WHEN cancel_requested THEN 'cancelled'
                       WHEN $2 = 'retryable' AND attempt < 3 THEN 'queued'
                       WHEN $2 = 'retryable' THEN 'failed'
                       ELSE $2 END,
                   stage = CASE
                       WHEN cancel_requested THEN 'cancelled'
                       WHEN $2 = 'retryable' AND attempt < 3 THEN 'retrying'
                       WHEN $2 = 'retryable' THEN 'failed'
                       ELSE $2 END,
                   progress = CASE
                       WHEN cancel_requested THEN progress
                       WHEN $2 = 'retryable' AND attempt < 3 THEN 0
                       WHEN $2 = 'completed' THEN 100
                       ELSE progress END,
                   available_at = CASE WHEN $2 = 'retryable' AND NOT cancel_requested AND attempt < 3
                       THEN NOW() + (1 << attempt::integer) * INTERVAL '1 second'
                       ELSE available_at END,
                   result = CASE WHEN cancel_requested THEN NULL ELSE $3 END,
                   finished_at = CASE WHEN $2 = 'retryable' AND NOT cancel_requested AND attempt < 3
                       THEN NULL ELSE NOW() END,
                   lease_until = NULL
               WHERE id = $1 AND status = 'running' AND lease_until > NOW()")
            .bind(id).bind(status).bind(result)
            .execute(&self.pool).await?;
        Ok(())
    }

    pub async fn cancel_device_job(&self, user: &str, id: &str) -> Result<Option<String>> {
        Ok(query_scalar("UPDATE device_jobs
            SET status = CASE WHEN status = 'queued' THEN 'cancelled' ELSE status END,
                stage = CASE WHEN status = 'queued' THEN 'cancelled' ELSE stage END,
                finished_at = CASE WHEN status = 'queued' THEN NOW() ELSE finished_at END,
                cancel_requested = TRUE
            WHERE user_id = $1 AND id = $2 AND status IN ('queued', 'running', 'cancelled')
            RETURNING CASE WHEN status = 'running' THEN 'cancelling' ELSE status END")
            .bind(user).bind(id).fetch_optional(&self.pool).await?)
    }

    pub async fn purge_device_jobs(&self) -> Result<()> {
        query("DELETE FROM device_jobs WHERE id IN (
                SELECT j.id FROM device_jobs j WHERE j.finished_at < NOW() - INTERVAL '30 days'
                  AND NOT EXISTS (SELECT 1 FROM artifacts WHERE job_id = j.id AND expires_at > NOW())
                ORDER BY j.finished_at LIMIT 32 FOR UPDATE SKIP LOCKED
               )")
            .execute(&self.pool).await?;
        Ok(())
    }

    pub async fn reserve_pty(&self, id: &str, user: &str, device: &str, instance: &str) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(hashtextextended($1, 19097))")
            .bind(user).execute(&mut *tx).await?;
        let count: i64 = query_scalar("SELECT COUNT(*) FROM pty_sessions
           WHERE user_id = $1 AND closed_at IS NULL AND created_at > NOW() - INTERVAL '30 minutes'")
            .bind(user).fetch_one(&mut *tx).await?;
        if count >= 8 { return Ok(false); }
        query("INSERT INTO pty_sessions (id, user_id, device_id, agent_instance) VALUES ($1, $2, $3, $4)")
            .bind(id).bind(user).bind(device).bind(instance).execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn list_pty(&self, user: &str, device: &str) -> Result<Vec<String>> {
        Ok(query_scalar("SELECT id FROM pty_sessions WHERE user_id = $1 AND device_id = $2
            AND closed_at IS NULL AND created_at > NOW() - INTERVAL '30 minutes'
            ORDER BY created_at DESC LIMIT 8")
            .bind(user).bind(device).fetch_all(&self.pool).await?)
    }

    pub async fn owns_pty(&self, id: &str, user: &str, device: &str, instance: &str) -> Result<bool> {
        Ok(query_scalar("SELECT EXISTS(SELECT 1 FROM pty_sessions WHERE id = $1 AND user_id = $2
            AND device_id = $3 AND agent_instance = $4 AND closed_at IS NULL AND created_at > NOW() - INTERVAL '30 minutes')")
            .bind(id).bind(user).bind(device).bind(instance).fetch_one(&self.pool).await?)
    }

    pub async fn reconcile_pty(&self, user: &str, device: &str, instance: Option<&str>) -> Result<()> {
        query("UPDATE pty_sessions SET closed_at = NOW()
               WHERE user_id = $1 AND device_id = $2 AND closed_at IS NULL
               AND ($3 IS NULL OR agent_instance IS DISTINCT FROM $3)")
            .bind(user).bind(device).bind(instance).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn close_pty(&self, id: &str, user: &str) -> Result<()> {
        query("UPDATE pty_sessions SET closed_at = NOW() WHERE id = $1 AND user_id = $2")
            .bind(id).bind(user).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn begin_terminal_job(&self, id: &str, user: &str, device: &str) -> Result<bool> {
        let mut transaction = self.pool.begin().await?;
        query("UPDATE terminal_jobs SET status = 'interrupted', finished_at = NOW()
               WHERE user_id = $1 AND device_id = $2 AND status = 'running'
               AND started_at < NOW() - INTERVAL '90 seconds'")
            .bind(user).bind(device)
            .execute(&mut *transaction).await?;
        let result = query("INSERT INTO terminal_jobs (id, user_id, device_id, status)
                            VALUES ($1, $2, $3, 'running') ON CONFLICT DO NOTHING")
            .bind(id).bind(user).bind(device)
            .execute(&mut *transaction).await?;
        transaction.commit().await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn finish_terminal_job(&self, id: &str, status: &str, exit_code: Option<i32>) -> Result<()> {
        let result = query("UPDATE terminal_jobs SET status = $2, exit_code = $3, finished_at = NOW()
                            WHERE id = $1 AND status = 'running'")
            .bind(id).bind(status).bind(exit_code)
            .execute(&self.pool).await?;
        anyhow::ensure!(result.rows_affected() == 1, "Terminal job is no longer running");
        Ok(())
    }

    pub async fn terminal_history(&self, user: &str, device: &str) -> Result<Vec<TerminalJob>> {
        let rows = query("SELECT id, exit_code, started_at,
                          CASE WHEN status = 'running' AND started_at < NOW() - INTERVAL '90 seconds'
                               THEN 'interrupted' ELSE status END AS effective_status,
                          finished_at
                          FROM terminal_jobs WHERE user_id = $1 AND device_id = $2
                          ORDER BY started_at DESC LIMIT 50")
            .bind(user).bind(device)
            .fetch_all(&self.pool).await?;
        Ok(rows.iter().map(|row| TerminalJob {
            id: row.get("id"),
            status: row.get("effective_status"),
            exit_code: row.get("exit_code"),
            started_at: row.get("started_at"),
            finished_at: row.get("finished_at"),
        }).collect())
    }

    pub async fn count_users(&self) -> Result<i64> {
        let row = query("SELECT COUNT(*) as cnt FROM users")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get::<i64, _>("cnt"))
    }

    pub async fn create_user(&self, email: &str, password_hash: &str, open_signup: bool) -> Result<Option<User>> {
        let norm = email.trim().to_lowercase();
        let default_name = norm.split('@').next().unwrap_or("user").to_string();
        let mut transaction = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(735214963)")
            .execute(&mut *transaction)
            .await?;
        let existing: i64 = query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&mut *transaction)
            .await?;
        if existing > 0 && !open_signup {
            return Ok(None);
        }
        let role = if existing == 0 { "admin" } else { "user" };
        let id = Uuid::new_v4().to_string();

        let row = query(
            "INSERT INTO users (id, email, username, password_hash, role) VALUES ($1, $2, $3, $4, $5)
             RETURNING id, email, username, password_hash, role, totp_secret, totp_enabled, email_verified, created_at",
        )
        .bind(&id)
        .bind(&norm)
        .bind(&default_name)
        .bind(password_hash)
        .bind(role)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|e| anyhow!("Email already registered or database error: {}", e))?;

        transaction.commit().await?;
        Ok(Some(Self::row_to_user(&row)))
    }

    fn row_to_user(r: &PgRow) -> User {
        User {
            id: r.get("id"),
            email: r.get("email"),
            username: r.get("username"),
            password_hash: r.get("password_hash"),
            role: r.get("role"),
            totp_secret: r.get("totp_secret"),
            totp_enabled: r.get("totp_enabled"),
            email_verified: r.get("email_verified"),
            created_at: r.get("created_at"),
        }
    }

    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<User>> {
        let norm = email.trim().to_lowercase();
        let row = query(
            "SELECT id, email, username, password_hash, role, totp_secret, totp_enabled, email_verified, created_at FROM users WHERE email = $1",
        )
        .bind(&norm)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn find_user_by_id(&self, user_id: &str) -> Result<Option<User>> {
        let row = query(
            "SELECT id, email, username, password_hash, role, totp_secret, totp_enabled, email_verified, created_at FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn set_email_otp(&self, user_id: &str, raw_otp: &str, mins: i64) -> Result<()> {
        let hashed = token_hash(raw_otp.trim());
        let exp = Utc::now() + Duration::minutes(mins);
        query("UPDATE users SET otp_hash = $1, otp_expires = $2 WHERE id = $3")
            .bind(&hashed)
            .bind(exp)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn mark_email_verified(&self, user_id: &str) -> Result<()> {
        query("UPDATE users SET email_verified = TRUE, otp_hash = NULL, otp_expires = NULL WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn verify_email_otp(&self, email: &str, raw_otp: &str) -> Result<Option<User>> {
        let norm = email.trim().to_lowercase();
        let hashed = token_hash(raw_otp.trim());
        let row = query(
            "UPDATE users
             SET email_verified = TRUE, otp_hash = NULL, otp_expires = NULL
             WHERE email = $1 AND otp_hash = $2 AND otp_expires > NOW()
             RETURNING id, email, username, password_hash, role, totp_secret, totp_enabled, email_verified, created_at",
        )
        .bind(&norm)
        .bind(&hashed)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn consume_reset_otp(
        &self,
        email: &str,
        raw_otp: &str,
        new_hash: &str,
    ) -> Result<Option<User>> {
        let norm = email.trim().to_lowercase();
        let hashed = token_hash(raw_otp.trim());
        let row = query(
            "UPDATE users
             SET password_hash = $3, email_verified = TRUE, otp_hash = NULL, otp_expires = NULL
             WHERE email = $1 AND otp_hash = $2 AND otp_expires > NOW()
             RETURNING id, email, username, password_hash, role, totp_secret, totp_enabled, email_verified, created_at",
        )
        .bind(&norm)
        .bind(&hashed)
        .bind(new_hash)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(ref r) = row {
            let uid: String = r.get("id");
            query("DELETE FROM sessions WHERE user_id = $1")
                .bind(&uid)
                .execute(&self.pool)
                .await?;
        }
        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn update_username(&self, user_id: &str, username: &str) -> Result<()> {
        query("UPDATE users SET username = $1 WHERE id = $2")
            .bind(username.trim())
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_password(
        &self,
        user_id: &str,
        new_hash: &str,
        keep_raw_token: Option<&str>,
    ) -> Result<()> {
        query("UPDATE users SET password_hash = $1 WHERE id = $2")
            .bind(new_hash)
            .bind(user_id)
            .execute(&self.pool)
            .await?;

        if let Some(tok) = keep_raw_token {
            let keep_hash = token_hash(tok);
            query("DELETE FROM sessions WHERE user_id = $1 AND token <> $2 AND token <> $3")
                .bind(user_id)
                .bind(&keep_hash)
                .bind(tok)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn set_totp_pending(&self, user_id: &str, secret: &str) -> Result<()> {
        query("UPDATE users SET totp_secret = $1 WHERE id = $2")
            .bind(secret)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn enable_totp(&self, user_id: &str) -> Result<()> {
        query("UPDATE users SET totp_enabled = TRUE WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn disable_totp(&self, user_id: &str) -> Result<()> {
        query("UPDATE users SET totp_enabled = FALSE, totp_secret = NULL WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_sessions(&self, user_id: &str) -> Result<Vec<SessionInfo>> {
        let rows = query(
            "SELECT LEFT(token, 12) AS id, label, created_at, expires_at
             FROM sessions WHERE user_id = $1 AND expires_at > NOW()
             ORDER BY created_at DESC",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| SessionInfo {
                id: r.get("id"),
                label: r.get("label"),
                created_at: r.get("created_at"),
                expires_at: r.get("expires_at"),
            })
            .collect())
    }

    pub async fn revoke_session_prefix(&self, user_id: &str, prefix: &str) -> Result<u64> {
        let pattern = format!("{}%", prefix.trim());
        let res = query("DELETE FROM sessions WHERE user_id = $1 AND token LIKE $2")
            .bind(user_id)
            .bind(&pattern)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    pub async fn create_session(&self, user_id: &str, label: &str, days: i64) -> Result<String> {
        let raw_token = format!("plxs_{}", Uuid::new_v4().simple());
        let hashed = token_hash(&raw_token);
        let expires = Utc::now() + Duration::days(days);
        query(
            "INSERT INTO sessions (token, user_id, label, expires_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(&hashed)
        .bind(user_id)
        .bind(label)
        .bind(expires)
        .execute(&self.pool)
        .await?;
        Ok(raw_token)
    }

    pub async fn verify_session(&self, raw_token: &str, allow_oauth: bool) -> Result<Option<User>> {
        let hashed = token_hash(raw_token);
        let row = query(
            "SELECT u.id, u.email, u.username, u.password_hash, u.role, u.totp_secret, u.totp_enabled, u.email_verified, u.created_at
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE (s.token = $1 OR s.token = $2) AND s.expires_at > NOW()
               AND ($3 OR s.label NOT LIKE 'oauth:%')",
        )
        .bind(&hashed)
        .bind(raw_token)
        .bind(allow_oauth)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn delete_session(&self, raw_token: &str) -> Result<()> {
        let hashed = token_hash(raw_token);
        query("DELETE FROM sessions WHERE token = $1 OR token = $2")
            .bind(&hashed)
            .bind(raw_token)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn save_device(
        &self,
        raw_token: &str,
        user_id: &str,
        device_id: &str,
        os: &str,
        mode: &str,
    ) -> Result<()> {
        let hashed = token_hash(raw_token);
        query(
            "INSERT INTO devices (token, user_id, device_id, name, os, mode) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(&hashed)
        .bind(user_id)
        .bind(device_id)
        .bind(device_id)
        .bind(os)
        .bind(mode)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_device_name(&self, device_id: &str, user_id: &str) -> Option<String> {
        let row = query(
            "SELECT name FROM devices WHERE device_id = $1 AND user_id = $2 AND revoked = FALSE ORDER BY last_seen DESC LIMIT 1",
        )
        .bind(device_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten()?;
        let name: String = row.get("name");
        if name.trim().is_empty() { None } else { Some(name) }
    }

    pub async fn rename_device(
        &self,
        user_id: &str,
        device_id: &str,
        new_name: &str,
        is_admin: bool,
    ) -> Result<u64> {
        let res = if is_admin {
            query("UPDATE devices SET name = $1 WHERE device_id = $2 AND revoked = FALSE")
                .bind(new_name)
                .bind(device_id)
                .execute(&self.pool)
                .await?
        } else {
            query(
                "UPDATE devices SET name = $1 WHERE device_id = $2 AND user_id = $3 AND revoked = FALSE",
            )
            .bind(new_name)
            .bind(device_id)
            .bind(user_id)
            .execute(&self.pool)
            .await?
        };
        Ok(res.rows_affected())
    }

    /// Returns `Some((user_id, device_id))` if the device token is valid and not revoked.
    pub async fn verify_device_token(&self, raw_token: &str) -> Result<Option<(String, String, String)>> {
        let hashed = token_hash(raw_token);
        let row = query(
            "UPDATE devices SET last_seen = NOW()
             WHERE (token = $1 OR token = $2) AND revoked = FALSE
             RETURNING user_id, device_id, mode",
        )
        .bind(&hashed)
        .bind(raw_token)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| (r.get("user_id"), r.get("device_id"), r.get("mode"))))
    }

    pub async fn list_paired_devices(&self, user_id: &str, is_admin: bool) -> Result<Vec<PairedDevice>> {
        let rows = if is_admin {
            query(
                "SELECT device_id, CASE WHEN name <> '' THEN name ELSE device_id END AS name, user_id, os, mode, revoked, created_at, last_seen
                 FROM devices WHERE revoked = FALSE ORDER BY last_seen DESC",
            )
            .fetch_all(&self.pool)
            .await?
        } else {
            query(
                "SELECT device_id, CASE WHEN name <> '' THEN name ELSE device_id END AS name, user_id, os, mode, revoked, created_at, last_seen
                 FROM devices WHERE user_id = $1 AND revoked = FALSE ORDER BY last_seen DESC",
            )
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?
        };

        Ok(rows
            .into_iter()
            .map(|r| PairedDevice {
                device_id: r.get("device_id"),
                name: r.get("name"),
                user_id: r.get("user_id"),
                os: r.get("os"),
                mode: r.get("mode"),
                revoked: r.get("revoked"),
                created_at: r.get("created_at"),
                last_seen: r.get("last_seen"),
            })
            .collect())
    }

    pub async fn revoke_device(&self, user_id: &str, device_id: &str, is_admin: bool) -> Result<u64> {
        let res = if is_admin {
            query("UPDATE devices SET revoked = TRUE, stop_acked_at = NULL WHERE device_id = $1")
                .bind(device_id)
                .execute(&self.pool)
                .await?
        } else {
            query("UPDATE devices SET revoked = TRUE, stop_acked_at = NULL WHERE device_id = $1 AND user_id = $2")
                .bind(device_id)
                .bind(user_id)
                .execute(&self.pool)
                .await?
        };
        Ok(res.rows_affected())
    }

    /// Returns `Some((user_id, device_id, mode, stop_acked))` if the token matches a revoked device.
    pub async fn verify_revoked_device_token(
        &self,
        raw_token: &str,
    ) -> Result<Option<(String, String, String, bool)>> {
        let hashed = token_hash(raw_token);
        let row = query(
            "SELECT user_id, device_id, mode, (stop_acked_at IS NOT NULL) AS stop_acked
             FROM devices
             WHERE (token = $1 OR token = $2) AND revoked = TRUE
             LIMIT 1",
        )
        .bind(&hashed)
        .bind(raw_token)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| {
            (
                r.get("user_id"),
                r.get("device_id"),
                r.get("mode"),
                r.get("stop_acked"),
            )
        }))
    }

    pub async fn acknowledge_device_stop(&self, user_id: &str, device_id: &str) -> Result<u64> {
        let res = query(
            "UPDATE devices
             SET stop_acked_at = COALESCE(stop_acked_at, NOW())
             WHERE device_id = $1 AND user_id = $2 AND revoked = TRUE",
        )
        .bind(device_id)
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    pub async fn create_oauth_client(
        &self,
        client_id: &str,
        client_name: &str,
        redirect_uris: Value,
    ) -> Result<()> {
        query(
            "INSERT INTO oauth_clients (client_id, client_name, redirect_uris) VALUES ($1, $2, $3)",
        )
        .bind(client_id)
        .bind(client_name)
        .bind(redirect_uris)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_oauth_client(&self, client_id: &str) -> Result<Option<(String, Value)>> {
        let row = query(
            "SELECT client_name, redirect_uris FROM oauth_clients WHERE client_id = $1",
        )
        .bind(client_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get("client_name"), r.get("redirect_uris"))))
    }

    pub async fn save_oauth_code(&self, rec: &OAuthCodeRecord) -> Result<()> {
        query(
            "INSERT INTO oauth_codes (code, client_id, user_id, redirect_uri, code_challenge, code_challenge_method, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&rec.code)
        .bind(&rec.client_id)
        .bind(&rec.user_id)
        .bind(&rec.redirect_uri)
        .bind(&rec.code_challenge)
        .bind(&rec.code_challenge_method)
        .bind(rec.expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn exchange_oauth_code(
        &self,
        code: &str,
        client_id: &str,
        redirect_uri: &str,
        challenge: &str,
    ) -> Result<Option<String>> {
        let token = format!("plxs_{}", Uuid::new_v4().simple());
        let result = query(
            "WITH consumed AS (
                DELETE FROM oauth_codes
                WHERE code = $1 AND client_id = $2 AND redirect_uri = $3
                    AND code_challenge = $4 AND code_challenge_method = 'S256'
                    AND expires_at > NOW()
                RETURNING user_id
             )
             INSERT INTO sessions (token, user_id, label, expires_at)
             SELECT $5, user_id, $6, NOW() + INTERVAL '720 hours' FROM consumed",
        )
        .bind(code)
        .bind(client_id)
        .bind(redirect_uri)
        .bind(challenge)
        .bind(token_hash(&token))
        .bind(format!("oauth:{client_id}"))
        .execute(&self.pool)
        .await?;
        Ok((result.rows_affected() == 1).then_some(token))
    }

    pub async fn log_audit(
        &self,
        user_id: &str,
        device_id: &str,
        tool: &str,
        ok: bool,
        duration_ms: i32,
    ) {
        let _ = query(
            "INSERT INTO audit_logs (user_id, device_id, tool, ok, duration_ms)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(user_id)
        .bind(device_id)
        .bind(tool)
        .bind(ok)
        .bind(duration_ms)
        .execute(&self.pool)
        .await;
    }

    pub async fn list_audit_logs(&self, user_id: &str, is_admin: bool) -> Result<Vec<AuditEntry>> {
        let rows = if is_admin {
            query(
                "SELECT id, user_id, device_id, tool, ok, duration_ms, created_at
                 FROM audit_logs ORDER BY id DESC LIMIT 50",
            )
            .fetch_all(&self.pool)
            .await?
        } else {
            query(
                "SELECT id, user_id, device_id, tool, ok, duration_ms, created_at
                 FROM audit_logs WHERE user_id = $1 ORDER BY id DESC LIMIT 50",
            )
            .bind(user_id)
            .fetch_all(&self.pool)
            .await?
        };

        Ok(rows
            .into_iter()
            .map(|r| AuditEntry {
                id: r.get("id"),
                user_id: r.get("user_id"),
                device_id: r.get("device_id"),
                tool: r.get("tool"),
                ok: r.get("ok"),
                duration_ms: r.get("duration_ms"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    pub async fn list_extensions(&self) -> Result<Vec<ExtensionRow>> {
        let rows = query(
            "SELECT id, slug, name, endpoint, health_url, token, enabled, admin_only, created_at
             FROM extensions ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let tok: String = r.get("token");
                ExtensionRow {
                    id: r.get("id"),
                    slug: r.get("slug"),
                    name: r.get("name"),
                    endpoint: r.get("endpoint"),
                    health_url: r.get("health_url"),
                    has_token: !tok.trim().is_empty(),
                    token: tok,
                    enabled: r.get("enabled"),
                    admin_only: r.get("admin_only"),
                    created_at: r.get("created_at"),
                }
            })
            .collect())
    }

    pub async fn get_extension_by_slug(&self, slug: &str) -> Option<ExtensionRow> {
        let row = query(
            "SELECT id, slug, name, endpoint, health_url, token, enabled, admin_only, created_at
             FROM extensions WHERE slug = $1",
        )
        .bind(slug)
        .fetch_optional(&self.pool)
        .await
        .ok()
        .flatten()?;

        let tok: String = row.get("token");
        Some(ExtensionRow {
            id: row.get("id"),
            slug: row.get("slug"),
            name: row.get("name"),
            endpoint: row.get("endpoint"),
            health_url: row.get("health_url"),
            has_token: !tok.trim().is_empty(),
            token: tok,
            enabled: row.get("enabled"),
            admin_only: row.get("admin_only"),
            created_at: row.get("created_at"),
        })
    }

    pub async fn create_extension(
        &self,
        slug: &str,
        name: &str,
        endpoint: &str,
        health_url: &str,
        token: &str,
        admin_only: bool,
    ) -> Result<()> {
        let id = format!("ext_{}", Uuid::new_v4().simple());
        query(
            "INSERT INTO extensions (id, slug, name, endpoint, health_url, token, enabled, admin_only)
             VALUES ($1, $2, $3, $4, $5, $6, TRUE, $7)",
        )
        .bind(&id)
        .bind(slug)
        .bind(name)
        .bind(endpoint)
        .bind(health_url)
        .bind(token)
        .bind(admin_only || slug == "kaggle")
        .execute(&self.pool)
        .await
        .map_err(|e| anyhow!("Extension slug already exists or DB error: {}", e))?;
        Ok(())
    }

    pub async fn update_extension_token(&self, slug: &str, token: &str) -> Result<u64> {
        let res = query("UPDATE extensions SET token = $1 WHERE slug = $2")
            .bind(token)
            .bind(slug)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    pub async fn toggle_extension(&self, slug: &str, enabled: bool) -> Result<u64> {
        let res = query("UPDATE extensions SET enabled = $1 WHERE slug = $2")
            .bind(enabled)
            .bind(slug)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    pub async fn delete_extension(&self, slug: &str) -> Result<u64> {
        let res = query("DELETE FROM extensions WHERE slug = $1")
            .bind(slug)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    /// Seeds a managed extension on startup or updates its token if empty/unchanged,
    /// preserving any manual enable/disable preference set by an admin.
    pub async fn ensure_managed_extension(
        &self,
        slug: &str,
        name: &str,
        endpoint: &str,
        health_url: &str,
        token: &str,
        admin_only: bool,
    ) -> Result<()> {
        let id = format!("ext_{}", Uuid::new_v4().simple());
        query(
            "INSERT INTO extensions (id, slug, name, endpoint, health_url, token, enabled, admin_only)
             VALUES ($1, $2, $3, $4, $5, $6, TRUE, $7)
             ON CONFLICT (slug) DO UPDATE
             SET token = CASE WHEN extensions.token = '' OR extensions.endpoint = EXCLUDED.endpoint THEN EXCLUDED.token ELSE extensions.token END,
                 health_url = CASE WHEN extensions.health_url = '' THEN EXCLUDED.health_url ELSE extensions.health_url END",
        )
        .bind(&id)
        .bind(slug)
        .bind(name)
        .bind(endpoint)
        .bind(health_url)
        .bind(token)
        .bind(admin_only)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn ping(&self) -> Result<()> {
        query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }
}
