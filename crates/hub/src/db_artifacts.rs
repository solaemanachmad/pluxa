use super::{query, query_scalar, Db, PgRow, Row};
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sha2::{Digest, Sha256};

const MAX_ACCOUNT_BYTES: i64 = 100 * 1024 * 1024;

#[derive(Serialize)]
pub(crate) struct Artifact {
    pub id: String,
    pub name: String,
    pub job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub size: i64,
    pub received: i64,
    pub sha256: String,
    pub state: String,
    pub ttl: i32,
    pub completed: bool,
    pub expires_at: DateTime<Utc>,
}

impl Artifact {
    fn from_row(row: PgRow) -> Self {
        Self {
            id: row.get("id"),
            name: row.get("name"),
            job_id: row.get("job_id"),
            run_id: row.try_get("run_id").ok().flatten(),
            size: row.get("size"),
            received: row.get("received"),
            sha256: row.get("sha256"),
            state: row.get("state"),
            ttl: row.get("ttl"),
            completed: row.get("completed"),
            expires_at: row.get("expires_at"),
        }
    }
}

pub(crate) enum Mutation {
    Saved(Artifact),
    Missing,
    Conflict,
    InvalidDigest,
}

impl Db {
    pub(crate) async fn create_artifact(
        &self,
        id: &str,
        user: &str,
        name: &str,
        size: i64,
        sha256: &str,
        job_id: Option<&str>,
    ) -> Result<Option<Artifact>> {
        let mut tx = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(hashtextextended($1, 622193))")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        if let Some(job_id) = job_id {
            let authorized: bool = query_scalar(
                "SELECT EXISTS (SELECT 1 FROM device_jobs WHERE id = $1 AND user_id = $2)",
            )
            .bind(job_id)
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
            if !authorized {
                return Ok(None);
            }
        }
        let (count, reserved): (i64, i64) = {
            let row = query(
                "SELECT COUNT(*) AS count, COALESCE(SUM(size), 0)::bigint AS reserved
                             FROM artifacts WHERE user_id = $1 AND expires_at > NOW()",
            )
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
            (row.get("count"), row.get("reserved"))
        };
        if count >= 32 || reserved + size > MAX_ACCOUNT_BYTES {
            return Ok(None);
        }
        let row = query(
            "INSERT INTO artifacts (id, user_id, name, size, sha256, job_id)
                         VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
        )
        .bind(id)
        .bind(user)
        .bind(name)
        .bind(size)
        .bind(sha256)
        .bind(job_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(Artifact::from_row(row)))
    }

    pub(crate) async fn list_artifacts(&self, user: &str) -> Result<Vec<Artifact>> {
        let rows = query(
            "SELECT * FROM artifacts WHERE user_id = $1 AND expires_at > NOW()
                          ORDER BY created_at DESC, id DESC LIMIT 32",
        )
        .bind(user)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Artifact::from_row).collect())
    }

    pub(crate) async fn append_artifact(
        &self,
        user: &str,
        id: &str,
        offset: i64,
        bytes: &[u8],
    ) -> Result<Mutation> {
        let mut tx = self.pool.begin().await?;
        let Some(row) = query(
            "SELECT * FROM artifacts WHERE user_id = $1 AND id = $2
                               AND expires_at > NOW() FOR UPDATE",
        )
        .bind(user)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(Mutation::Missing);
        };
        let artifact = Artifact::from_row(row);
        if offset < artifact.received {
            let previous: Option<Vec<u8>> = query_scalar(
                "SELECT data FROM artifact_chunks WHERE artifact_id = $1 AND byte_offset = $2",
            )
            .bind(id)
            .bind(offset)
            .fetch_optional(&mut *tx)
            .await?;
            return Ok(if previous.as_deref() == Some(bytes) {
                Mutation::Saved(artifact)
            } else {
                Mutation::Conflict
            });
        }
        let max_chunk = (artifact.size - offset).min(1048576);
        let size_ok = if artifact.state == "active" {
            !bytes.is_empty() && (bytes.len() as i64) <= max_chunk
        } else {
            bytes.len() as i64 == max_chunk
        };
        if artifact.completed || offset != artifact.received || !size_ok {
            return Ok(Mutation::Conflict);
        }
        query("INSERT INTO artifact_chunks (artifact_id, byte_offset, data) VALUES ($1, $2, $3)")
            .bind(id)
            .bind(offset)
            .bind(bytes)
            .execute(&mut *tx)
            .await?;
        let updated =
            query("UPDATE artifacts SET received = received + $2 WHERE id = $1 RETURNING *")
                .bind(id)
                .bind(bytes.len() as i64)
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(Mutation::Saved(Artifact::from_row(updated)))
    }

    pub(crate) async fn finalize_artifact(&self, user: &str, id: &str) -> Result<Mutation> {
        let mut tx = self.pool.begin().await?;
        let Some(row) = query(
            "SELECT * FROM artifacts WHERE user_id = $1 AND id = $2
                               AND expires_at > NOW() FOR UPDATE",
        )
        .bind(user)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(Mutation::Missing);
        };
        let artifact = Artifact::from_row(row);
        if artifact.completed {
            return Ok(Mutation::Saved(artifact));
        }
        if artifact.received != artifact.size {
            return Ok(Mutation::Conflict);
        }
        let chunks: Vec<Vec<u8>> = query(
            "SELECT data FROM artifact_chunks
               WHERE artifact_id = $1 ORDER BY byte_offset",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|row| row.get("data"))
        .collect();
        let mut hash = Sha256::new();
        for chunk in chunks {
            hash.update(chunk);
        }
        if format!("{:x}", hash.finalize()) != artifact.sha256 {
            return Ok(Mutation::InvalidDigest);
        }
        let updated = query(
            "UPDATE artifacts
             SET completed = TRUE, state = 'completed', expires_at = NOW() + (ttl * INTERVAL '1 hour')
             WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Mutation::Saved(Artifact::from_row(updated)))
    }

    pub(crate) async fn set_retention(
        &self,
        user: &str,
        id: &str,
        hours: i32,
    ) -> Result<Option<Artifact>> {
        let row = query(
            "UPDATE artifacts
             SET ttl = $3, expires_at = NOW() + ($3 * INTERVAL '1 hour')
             WHERE user_id = $1 AND id = $2 AND expires_at > NOW()
             RETURNING *",
        )
        .bind(user)
        .bind(id)
        .bind(hours)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(Artifact::from_row))
    }

    pub(crate) async fn start_transfer(
        &self,
        id: &str,
        user: &str,
        name: &str,
        size: i64,
        ttl: i32,
        job: Option<&str>,
        source: &str,
        instance: &str,
    ) -> Result<Option<Artifact>> {
        let mut tx = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(hashtextextended($1, 622193))")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        if let Some(job_id) = job {
            let authorized: bool = query_scalar(
                "SELECT EXISTS (SELECT 1 FROM device_jobs WHERE id = $1 AND user_id = $2)",
            )
            .bind(job_id)
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
            if !authorized {
                return Ok(None);
            }
        }
        let (count, reserved): (i64, i64) = {
            let row = query(
                "SELECT COUNT(*) AS count, COALESCE(SUM(size), 0)::bigint AS reserved
                 FROM artifacts WHERE user_id = $1 AND expires_at > NOW()",
            )
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
            (row.get("count"), row.get("reserved"))
        };
        if count >= 32 || reserved + size > MAX_ACCOUNT_BYTES {
            return Ok(None);
        }
        let row = query(
            "INSERT INTO artifacts (id, user_id, name, size, sha256, job_id, state, ttl, source, instance)
             VALUES ($1, $2, $3, $4, '', $5, 'active', $6, $7, $8) RETURNING *",
        )
        .bind(id)
        .bind(user)
        .bind(name)
        .bind(size)
        .bind(job)
        .bind(ttl)
        .bind(source)
        .bind(instance)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(Artifact::from_row(row)))
    }

    pub(crate) async fn finish_transfer(
        &self,
        user: &str,
        id: &str,
    ) -> Result<Option<(Artifact, Vec<u8>)>> {
        let mut tx = self.pool.begin().await?;
        let Some(row) = query(
            "SELECT * FROM artifacts WHERE user_id = $1 AND id = $2
             AND state = 'active' AND expires_at > NOW() FOR UPDATE",
        )
        .bind(user)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        let artifact = Artifact::from_row(row);
        if artifact.received != artifact.size {
            return Ok(None);
        }
        let chunks: Vec<Vec<u8>> = query(
            "SELECT data FROM artifact_chunks
             WHERE artifact_id = $1 ORDER BY byte_offset",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|row| row.get("data"))
        .collect();
        let mut body = Vec::with_capacity(artifact.size as usize);
        let mut hash = Sha256::new();
        for chunk in chunks {
            hash.update(&chunk);
            body.extend_from_slice(&chunk);
        }
        let digest = format!("{:x}", hash.finalize());
        let updated = query(
            "UPDATE artifacts
             SET sha256 = $2, completed = TRUE, state = 'completed',
                 expires_at = NOW() + (ttl * INTERVAL '1 hour')
             WHERE id = $1 RETURNING *",
        )
        .bind(id)
        .bind(&digest)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some((Artifact::from_row(updated), body)))
    }

    pub(crate) async fn interrupt_transfer(
        &self,
        user: &str,
        id: &str,
    ) -> Result<Option<Artifact>> {
        let row = query(
            "UPDATE artifacts SET state = 'interrupted'
             WHERE user_id = $1 AND id = $2 AND state = 'active'
             RETURNING *",
        )
        .bind(user)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(Artifact::from_row))
    }

    pub(crate) async fn interrupt_device_transfers(
        &self,
        user: &str,
        device: &str,
        instance: &str,
    ) -> Result<u64> {
        let res = query(
            "UPDATE artifacts SET state = 'interrupted'
             WHERE user_id = $1 AND source = $2 AND state = 'active'
               AND instance IS DISTINCT FROM $3",
        )
        .bind(user)
        .bind(device)
        .bind(instance)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    pub(crate) async fn artifact_chunk(
        &self,
        user: &str,
        id: &str,
        offset: i64,
    ) -> Result<Option<Vec<u8>>> {
        Ok(query_scalar(
            "SELECT chunk.data FROM artifact_chunks chunk JOIN artifacts artifact
                        ON artifact.id = chunk.artifact_id
                        WHERE artifact.user_id = $1 AND artifact.id = $2 AND artifact.completed
                        AND artifact.expires_at > NOW() AND chunk.byte_offset = $3",
        )
        .bind(user)
        .bind(id)
        .bind(offset)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn delete_artifact(&self, user: &str, id: &str) -> Result<bool> {
        let result = query("DELETE FROM artifacts WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(user)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() == 1)
    }

    pub(crate) async fn list_run_artifacts(&self, user: &str, run_id: &str) -> Result<Vec<Artifact>> {
        let rows = query(
            "SELECT * FROM artifacts WHERE user_id = $1 AND run_id = $2 AND expires_at > NOW()
             ORDER BY created_at DESC",
        )
        .bind(user)
        .bind(run_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Artifact::from_row).collect())
    }

    pub(crate) async fn import_run_artifact(
        &self,
        id: &str,
        user: &str,
        run_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<Option<Artifact>> {
        let size = bytes.len() as i64;
        if size > 25 * 1024 * 1024 {
            return Ok(None);
        }
        let mut tx = self.pool.begin().await?;
        query("SELECT pg_advisory_xact_lock(hashtextextended($1, 622193))")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        let (count, reserved): (i64, i64) = {
            let row = query(
                "SELECT COUNT(*) AS count, COALESCE(SUM(size), 0)::bigint AS reserved
                 FROM artifacts WHERE user_id = $1 AND expires_at > NOW()",
            )
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
            (row.get("count"), row.get("reserved"))
        };
        if count >= 32 || reserved + size > MAX_ACCOUNT_BYTES {
            return Ok(None);
        }
        let digest = format!("{:x}", Sha256::digest(bytes));
        let row = query(
            "INSERT INTO artifacts (id, user_id, name, size, received, sha256, run_id, completed, state, ttl, expires_at)
             VALUES ($1, $2, $3, $4, $4, $5, $6, TRUE, 'completed', 168, NOW() + INTERVAL '7 days') RETURNING *",
        )
        .bind(id)
        .bind(user)
        .bind(name)
        .bind(size)
        .bind(&digest)
        .bind(run_id)
        .fetch_one(&mut *tx)
        .await?;
        for (idx, chunk) in bytes.chunks(1048576).enumerate() {
            let offset = (idx * 1048576) as i64;
            query("INSERT INTO artifact_chunks (artifact_id, byte_offset, data) VALUES ($1, $2, $3)")
                .bind(id)
                .bind(offset)
                .bind(chunk)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(Some(Artifact::from_row(row)))
    }

    pub(crate) async fn purge_artifacts(&self) -> Result<()> {
        query(
            "DELETE FROM artifacts WHERE id IN (SELECT id FROM artifacts WHERE expires_at <= NOW()
               ORDER BY expires_at LIMIT 32 FOR UPDATE SKIP LOCKED)",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
