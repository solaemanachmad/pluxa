use crate::db::{Db, User};
use crate::shield::constant_eq;
use anyhow::{anyhow, Result};
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::http::HeaderMap;
use chrono::{DateTime, Duration, Utc};
use proto::AccessMode;
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairSession {
    pub code: String,
    pub device_id: String,
    pub os: String,
    pub mode: AccessMode,
    pub approved: bool,
    pub issued_token: Option<String>,
    #[serde(skip_serializing)]
    pub expires_at: DateTime<Utc>,
}

/// Authenticated operator principal (PostgreSQL Email account or admin bootstrap).
#[derive(Debug, Clone, Serialize)]
pub struct AuthPrincipal {
    pub user_id: String,
    pub email: String,
    pub username: String,
    pub role: String,
    pub totp_enabled: bool,
}

impl AuthPrincipal {
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
}

#[derive(Clone, Default)]
pub struct PairStore {
    sessions: Arc<RwLock<HashMap<String, PairSession>>>,
}

impl PairStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn create_pair_code(
        &self,
        device_id: String,
        os: String,
        mode: AccessMode,
    ) -> PairSession {
        let now = Utc::now();
        let mut map = self.sessions.write().await;
        map.retain(|_, s| s.expires_at > now);

        let raw = Uuid::new_v4().simple().to_string().to_uppercase();
        let code = format!("PLX-{}", &raw[..4]);
        let session = PairSession {
            code: code.clone(),
            device_id,
            os,
            mode,
            approved: false,
            issued_token: None,
            expires_at: now + Duration::minutes(5),
        };
        map.insert(code, session.clone());
        session
    }

    pub async fn approve_code(
        &self,
        code: &str,
        owner_user_id: &str,
        db: &Db,
    ) -> Result<Option<PairSession>> {
        let now = Utc::now();
        let key = code.trim().to_uppercase();
        let mut sessions = self.sessions.write().await;
        sessions.retain(|_, s| s.expires_at > now);

        let Some(session) = sessions.get_mut(&key) else {
            return Ok(None);
        };
        if !session.approved {
            let token = format!("plx_{}", Uuid::new_v4().simple());
            db.save_device(
                &token,
                owner_user_id,
                &session.device_id,
                &session.os,
                session.mode.as_str(),
            )
            .await?;
            session.approved = true;
            session.issued_token = Some(token);
        }
        Ok(Some(session.clone()))
    }

    /// One-time claim: once approved and retrieved by the agent, the token is cleared from RAM.
    pub async fn poll_code(&self, code: &str) -> Option<PairSession> {
        let now = Utc::now();
        let key = code.trim().to_uppercase();
        let mut sessions = self.sessions.write().await;
        sessions.retain(|_, s| s.expires_at > now);

        let session = sessions.get(&key)?.clone();
        if session.approved {
            sessions.remove(&key);
        }
        Some(session)
    }

    pub async fn list_pending(&self) -> Vec<PairSession> {
        let now = Utc::now();
        self.sessions
            .read()
            .await
            .values()
            .filter(|s| !s.approved && s.expires_at > now)
            .cloned()
            .collect()
    }
}

pub fn hash_password(password: &str) -> Result<String> {
    if password.len() < 8 {
        return Err(anyhow!("Password must be at least 8 characters long."));
    }
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| anyhow!("Password hashing error: {}", e))?;
    Ok(hash.to_string())
}

pub fn verify_password(password: &str, hash_str: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash_str) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn extract_bearer(headers: &HeaderMap) -> Option<String> {
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        let trimmed = auth.trim();
        let token = trimmed
            .strip_prefix("Bearer ")
            .or_else(|| trimmed.strip_prefix("bearer "))
            .unwrap_or(trimmed)
            .trim();
        if !token.is_empty() {
            return Some(token.to_string());
        }
    }
    if let Some(key) = headers.get("x-pluxa-token").and_then(|v| v.to_str().ok()) {
        let t = key.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    None
}

pub async fn resolve_principal(
    headers: &HeaderMap,
    db: &Db,
    master_token: &str,
) -> Option<AuthPrincipal> {
    let token = extract_bearer(headers)?;

    if let Ok(Some(user)) = db.verify_session(&token).await {
        return Some(principal_from_user(user));
    }

    if !master_token.is_empty() && constant_eq(&token, master_token) {
        return Some(AuthPrincipal {
            user_id: "system".to_string(),
            email: "admin@pluxa.tech".to_string(),
            username: "admin".to_string(),
            role: "admin".to_string(),
            totp_enabled: false,
        });
    }

    None
}

pub fn principal_from_user(u: User) -> AuthPrincipal {
    let uname = if u.username.is_empty() {
        u.email.split('@').next().unwrap_or("user").to_string()
    } else {
        u.username
    };
    AuthPrincipal {
        user_id: u.id,
        email: u.email,
        username: uname,
        role: u.role,
        totp_enabled: u.totp_enabled,
    }
}

pub async fn verify_agent_token(token: &str, db: &Db, master_token: &str) -> Option<String> {
    if !master_token.is_empty() && constant_eq(token, master_token) {
        return Some("system".to_string());
    }
    if let Ok(Some((user_id, _device_id))) = db.verify_device_token(token).await {
        return Some(user_id);
    }
    None
}
