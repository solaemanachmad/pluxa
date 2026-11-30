use proto::AccessMode;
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
}

#[derive(Clone, Default)]
pub struct AuthStore {
    sessions: Arc<RwLock<HashMap<String, PairSession>>>,
    device_tokens: Arc<RwLock<HashMap<String, String>>>, // token -> device_id
}

impl AuthStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Generates a short human-readable pairing code (e.g., "PLX-84F2") for a new PC agent.
    pub async fn create_pair_code(
        &self,
        device_id: String,
        os: String,
        mode: AccessMode,
    ) -> PairSession {
        let raw = Uuid::new_v4().simple().to_string().to_uppercase();
        let code = format!("PLX-{}", &raw[..4]);
        let session = PairSession {
            code: code.clone(),
            device_id,
            os,
            mode,
            approved: false,
            issued_token: None,
        };
        self.sessions
            .write()
            .await
            .insert(code.clone(), session.clone());
        session
    }

    /// Approves a pending pairing code and issues a permanent device token.
    pub async fn approve_code(&self, code: &str) -> Option<PairSession> {
        let key = code.trim().to_uppercase();
        let mut sessions = self.sessions.write().await;
        let session = sessions.get_mut(&key)?;
        if !session.approved {
            let token = format!("plx_{}", Uuid::new_v4().simple());
            session.approved = true;
            session.issued_token = Some(token.clone());
            self.device_tokens
                .write()
                .await
                .insert(token, session.device_id.clone());
        }
        Some(session.clone())
    }

    pub async fn poll_code(&self, code: &str) -> Option<PairSession> {
        let key = code.trim().to_uppercase();
        self.sessions.read().await.get(&key).cloned()
    }

    pub async fn list_pending(&self) -> Vec<PairSession> {
        self.sessions
            .read()
            .await
            .values()
            .filter(|s| !s.approved)
            .cloned()
            .collect()
    }

    /// Verifies either the master token or an issued per-device token.
    pub async fn verify_agent_token(&self, token: &str, master_token: &str) -> bool {
        if token == master_token {
            return true;
        }
        self.device_tokens.read().await.contains_key(token)
    }
}
