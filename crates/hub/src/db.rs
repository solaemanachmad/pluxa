use crate::shield::token_hash;
use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{postgres::PgPoolOptions, PgPool, Row};
use uuid::Uuid;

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

#[derive(Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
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
            r#"INSERT INTO extensions (id, slug, name, endpoint, health_url, enabled)
               VALUES ('ext_research', 'research', 'Research', 'http://pluxa-research:8000/mcp', 'http://pluxa-research:8000/health', FALSE)
               ON CONFLICT (slug) DO NOTHING"#,
            r#"UPDATE extensions
               SET endpoint = 'http://pluxa-research:8000/mcp', health_url = 'http://pluxa-research:8000/health'
               WHERE slug = 'research' AND endpoint = 'http://hub:8000/mcp'"#,
        ];

        let mut transaction = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(735214962)")
            .execute(&mut *transaction)
            .await?;
        for sql in stmts {
            sqlx::query(sql).execute(&mut *transaction).await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn count_users(&self) -> Result<i64> {
        let row = sqlx::query("SELECT COUNT(*) as cnt FROM users")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.get::<i64, _>("cnt"))
    }

    pub async fn create_user(&self, email: &str, password_hash: &str, open_signup: bool) -> Result<Option<User>> {
        let norm = email.trim().to_lowercase();
        let default_name = norm.split('@').next().unwrap_or("user").to_string();
        let mut transaction = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(735214963)")
            .execute(&mut *transaction)
            .await?;
        let existing: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&mut *transaction)
            .await?;
        if existing > 0 && !open_signup {
            return Ok(None);
        }
        let role = if existing == 0 { "admin" } else { "user" };
        let id = Uuid::new_v4().to_string();

        let row = sqlx::query(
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

    fn row_to_user(r: &sqlx::postgres::PgRow) -> User {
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
        let row = sqlx::query(
            "SELECT id, email, username, password_hash, role, totp_secret, totp_enabled, email_verified, created_at FROM users WHERE email = $1",
        )
        .bind(&norm)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn find_user_by_id(&self, user_id: &str) -> Result<Option<User>> {
        let row = sqlx::query(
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
        sqlx::query("UPDATE users SET otp_hash = $1, otp_expires = $2 WHERE id = $3")
            .bind(&hashed)
            .bind(exp)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn mark_email_verified(&self, user_id: &str) -> Result<()> {
        sqlx::query("UPDATE users SET email_verified = TRUE, otp_hash = NULL, otp_expires = NULL WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn verify_email_otp(&self, email: &str, raw_otp: &str) -> Result<Option<User>> {
        let norm = email.trim().to_lowercase();
        let hashed = token_hash(raw_otp.trim());
        let row = sqlx::query(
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
        let row = sqlx::query(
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
            sqlx::query("DELETE FROM sessions WHERE user_id = $1")
                .bind(&uid)
                .execute(&self.pool)
                .await?;
        }
        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn update_username(&self, user_id: &str, username: &str) -> Result<()> {
        sqlx::query("UPDATE users SET username = $1 WHERE id = $2")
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
        sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
            .bind(new_hash)
            .bind(user_id)
            .execute(&self.pool)
            .await?;

        if let Some(tok) = keep_raw_token {
            let keep_hash = token_hash(tok);
            sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token <> $2 AND token <> $3")
                .bind(user_id)
                .bind(&keep_hash)
                .bind(tok)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn set_totp_pending(&self, user_id: &str, secret: &str) -> Result<()> {
        sqlx::query("UPDATE users SET totp_secret = $1 WHERE id = $2")
            .bind(secret)
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn enable_totp(&self, user_id: &str) -> Result<()> {
        sqlx::query("UPDATE users SET totp_enabled = TRUE WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn disable_totp(&self, user_id: &str) -> Result<()> {
        sqlx::query("UPDATE users SET totp_enabled = FALSE, totp_secret = NULL WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn list_sessions(&self, user_id: &str) -> Result<Vec<SessionInfo>> {
        let rows = sqlx::query(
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
        let res = sqlx::query("DELETE FROM sessions WHERE user_id = $1 AND token LIKE $2")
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
        sqlx::query(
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

    pub async fn verify_session(&self, raw_token: &str) -> Result<Option<User>> {
        let hashed = token_hash(raw_token);
        let row = sqlx::query(
            "SELECT u.id, u.email, u.username, u.password_hash, u.role, u.totp_secret, u.totp_enabled, u.email_verified, u.created_at
             FROM sessions s
             JOIN users u ON u.id = s.user_id
             WHERE (s.token = $1 OR s.token = $2) AND s.expires_at > NOW()",
        )
        .bind(&hashed)
        .bind(raw_token)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.as_ref().map(Self::row_to_user))
    }

    pub async fn delete_session(&self, raw_token: &str) -> Result<()> {
        let hashed = token_hash(raw_token);
        sqlx::query("DELETE FROM sessions WHERE token = $1 OR token = $2")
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
        sqlx::query(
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
        let row = sqlx::query(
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
            sqlx::query("UPDATE devices SET name = $1 WHERE device_id = $2 AND revoked = FALSE")
                .bind(new_name)
                .bind(device_id)
                .execute(&self.pool)
                .await?
        } else {
            sqlx::query(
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
        let row = sqlx::query(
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
            sqlx::query(
                "SELECT device_id, CASE WHEN name <> '' THEN name ELSE device_id END AS name, user_id, os, mode, revoked, created_at, last_seen
                 FROM devices WHERE revoked = FALSE ORDER BY last_seen DESC",
            )
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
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
            sqlx::query("UPDATE devices SET revoked = TRUE WHERE device_id = $1")
                .bind(device_id)
                .execute(&self.pool)
                .await?
        } else {
            sqlx::query("UPDATE devices SET revoked = TRUE WHERE device_id = $1 AND user_id = $2")
                .bind(device_id)
                .bind(user_id)
                .execute(&self.pool)
                .await?
        };
        Ok(res.rows_affected())
    }

    pub async fn create_oauth_client(
        &self,
        client_id: &str,
        client_name: &str,
        redirect_uris: Value,
    ) -> Result<()> {
        sqlx::query(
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
        let row = sqlx::query(
            "SELECT client_name, redirect_uris FROM oauth_clients WHERE client_id = $1",
        )
        .bind(client_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| (r.get("client_name"), r.get("redirect_uris"))))
    }

    pub async fn save_oauth_code(&self, rec: &OAuthCodeRecord) -> Result<()> {
        sqlx::query(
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
        let result = sqlx::query(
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
        let _ = sqlx::query(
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
            sqlx::query(
                "SELECT id, user_id, device_id, tool, ok, duration_ms, created_at
                 FROM audit_logs ORDER BY id DESC LIMIT 50",
            )
            .fetch_all(&self.pool)
            .await?
        } else {
            sqlx::query(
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
        let rows = sqlx::query(
            "SELECT id, slug, name, endpoint, health_url, token, enabled, created_at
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
                    created_at: r.get("created_at"),
                }
            })
            .collect())
    }

    pub async fn get_extension_by_slug(&self, slug: &str) -> Option<ExtensionRow> {
        let row = sqlx::query(
            "SELECT id, slug, name, endpoint, health_url, token, enabled, created_at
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
    ) -> Result<()> {
        let id = format!("ext_{}", Uuid::new_v4().simple());
        sqlx::query(
            "INSERT INTO extensions (id, slug, name, endpoint, health_url, token, enabled)
             VALUES ($1, $2, $3, $4, $5, $6, TRUE)",
        )
        .bind(&id)
        .bind(slug)
        .bind(name)
        .bind(endpoint)
        .bind(health_url)
        .bind(token)
        .execute(&self.pool)
        .await
        .map_err(|e| anyhow!("Extension slug already exists or DB error: {}", e))?;
        Ok(())
    }

    pub async fn update_extension_token(&self, slug: &str, token: &str) -> Result<u64> {
        let res = sqlx::query("UPDATE extensions SET token = $1 WHERE slug = $2")
            .bind(token)
            .bind(slug)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    pub async fn toggle_extension(&self, slug: &str, enabled: bool) -> Result<u64> {
        let res = sqlx::query("UPDATE extensions SET enabled = $1 WHERE slug = $2")
            .bind(enabled)
            .bind(slug)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    pub async fn delete_extension(&self, slug: &str) -> Result<u64> {
        let res = sqlx::query("DELETE FROM extensions WHERE slug = $1")
            .bind(slug)
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }
}
