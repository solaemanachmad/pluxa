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
    #[serde(skip)]
    pub claim_secret: String,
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
        self.role == "admin" || self.is_super_admin()
    }

    pub fn is_super_admin(&self) -> bool {
        self.role == "super_admin"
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

        let code = loop {
            let raw = Uuid::new_v4().simple().to_string().to_uppercase();
            let candidate = format!("PLX-{}", &raw[..12]);
            if !map.contains_key(&candidate) {
                break candidate;
            }
        };
        let session = PairSession {
            code: code.clone(),
            device_id,
            os,
            mode,
            claim_secret: Uuid::new_v4().simple().to_string(),
            approved: false,
            issued_token: None,
            expires_at: now + Duration::minutes(5),
        };
        map.insert(code, session.clone());
        session
    }

    pub async fn preview_code(&self, code: &str) -> Option<PairSession> {
        let key = code.trim().to_uppercase();
        self.sessions
            .read()
            .await
            .get(&key)
            .filter(|session| !session.approved && session.expires_at > Utc::now())
            .cloned()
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
        if session.approved {
            return Ok(None);
        }
        {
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
    pub async fn poll_code(&self, code: &str, claim_secret: &str) -> Option<PairSession> {
        let now = Utc::now();
        let key = code.trim().to_uppercase();
        let mut sessions = self.sessions.write().await;
        sessions.retain(|_, s| s.expires_at > now);

        let session = sessions.get(&key)?.clone();
        if !constant_eq(claim_secret, &session.claim_secret) {
            return None;
        }
        if session.approved {
            sessions.remove(&key);
        }
        Some(session)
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
    resolve_session(headers, db, master_token, false).await
}

pub async fn resolve_mcp_principal(
    headers: &HeaderMap,
    db: &Db,
    master_token: &str,
) -> Option<AuthPrincipal> {
    resolve_session(headers, db, master_token, true).await
}

async fn resolve_session(
    headers: &HeaderMap,
    db: &Db,
    master_token: &str,
    allow_oauth: bool,
) -> Option<AuthPrincipal> {
    let token = extract_bearer(headers)?;

    if let Ok(Some(user)) = db.verify_session(&token, allow_oauth).await {
        return Some(principal_from_user(user));
    }

    if !master_token.is_empty() && constant_eq(&token, master_token) {
        return Some(AuthPrincipal {
            user_id: "system".to_string(),
            email: "admin@pluxa.tech".to_string(),
            username: "admin".to_string(),
            role: "super_admin".to_string(),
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
    let role = if u.role == "admin"
        && u.email_verified
        && std::env::var("PLUXA_SUPER_ADMIN_EMAIL")
            .is_ok_and(|email| u.email.eq_ignore_ascii_case(email.trim()))
    {
        "super_admin".to_string()
    } else {
        u.role
    };
    AuthPrincipal {
        user_id: u.id,
        email: u.email,
        username: uname,
        role,
        totp_enabled: u.totp_enabled,
    }
}

pub async fn verify_agent_token(
    token: &str,
    device_id: &str,
    mode: AccessMode,
    db: &Db,
    master_token: &str,
) -> Option<String> {
    if !master_token.is_empty() && constant_eq(token, master_token) {
        return Some("system".to_string());
    }
    if let Ok(Some((user_id, bound_device, bound_mode))) = db.verify_device_token(token).await {
        if bound_device == device_id && bound_mode == mode.as_str() {
            return Some(user_id);
        }
    }
    None
}

pub async fn verify_revoked_agent_token(
    token: &str,
    device_id: &str,
    mode: AccessMode,
    db: &Db,
) -> Option<(String, bool)> {
    if let Ok(Some((user_id, bound_device, bound_mode, stop_acked))) =
        db.verify_revoked_device_token(token).await
    {
        if bound_device == device_id && bound_mode == mode.as_str() {
            return Some((user_id, stop_acked));
        }
    }
    None
}

#[cfg(test)]
mod pairing_tests {
    use super::*;

    #[tokio::test]
    async fn pairing_codes_are_unique_and_well_formed() {
        let store = PairStore::new();
        let mut codes = std::collections::HashSet::new();
        for i in 0..128 {
            let session = store
                .create_pair_code(format!("test-{i}"), "linux".into(), AccessMode::Readonly)
                .await;
            assert_eq!(session.code.len(), 16);
            assert!(session.code.starts_with("PLX-"));
            assert!(session.code[4..].chars().all(|c| c.is_ascii_hexdigit()));
            assert!(codes.insert(session.code));
        }
    }

    #[tokio::test]
    async fn approved_pairing_can_only_be_claimed_once() {
        let store = PairStore::new();
        let session = store
            .create_pair_code("test".into(), "linux".into(), AccessMode::Readonly)
            .await;
        store
            .sessions
            .write()
            .await
            .get_mut(&session.code)
            .unwrap()
            .approved = true;
        assert!(store.poll_code(&session.code, "wrong").await.is_none());
        assert!(store
            .poll_code(&session.code, &session.claim_secret)
            .await
            .is_some());
        assert!(store
            .poll_code(&session.code, &session.claim_secret)
            .await
            .is_none());
    }
}
