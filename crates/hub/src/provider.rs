use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Capabilities {
    pub version: String,
    pub cancel: bool,
    pub artifacts: bool,
}

#[derive(Debug, Clone)]
pub struct SubmitRequest {
    pub target: String,
    pub workflow: String,
    pub revision: String,
    pub correlation: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubmitOutcome {
    Accepted { external_id: Option<String> },
    Ambiguous,
    Throttled,
    Rejected(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteArtifact {
    pub id: String,
    pub name: String,
    pub size: i64,
    pub url: String,
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    fn validate(&self, req: &SubmitRequest) -> Result<()>;
    async fn submit(&self, req: &SubmitRequest) -> Result<SubmitOutcome>;
    async fn reconcile(&self, req: &SubmitRequest) -> Result<Option<(String, RunState)>>;
    async fn status(&self, target: &str, external_id: &str) -> Result<RunState>;
    async fn cancel(&self, target: &str, external_id: &str) -> Result<bool>;
    async fn artifacts(&self, target: &str, external_id: &str) -> Result<Vec<RemoteArtifact>>;
    async fn download(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>>;
}

pub struct GitHub {
    api_base: String,
    token: String,
    allowed_repos: Vec<String>,
    allowed_workflows: Vec<String>,
    allowed_refs: Vec<String>,
    http: Client,
}

impl GitHub {
    pub fn from_env() -> Option<Self> {
        let token = std::env::var("PLUXA_GITHUB_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())?;
        let repos = csv_env("PLUXA_GITHUB_REPOS");
        let workflows = {
            let list = csv_env("PLUXA_GITHUB_WORKFLOWS");
            if list.is_empty() {
                vec!["pluxa-smoke.yml".to_string()]
            } else {
                list
            }
        };
        let refs = csv_env("PLUXA_GITHUB_REFS");
        let base = std::env::var("PLUXA_GITHUB_API")
            .unwrap_or_else(|_| "https://api.github.com".to_string());
        Some(Self::with_policy(base, token, repos, workflows, refs))
    }

    pub fn new(api_base: String, token: String, allowed_repos: Vec<String>) -> Self {
        Self::with_policy(
            api_base,
            token,
            allowed_repos,
            vec!["pluxa-smoke.yml".to_string()],
            Vec::new(),
        )
    }

    pub fn with_policy(
        api_base: String,
        token: String,
        allowed_repos: Vec<String>,
        allowed_workflows: Vec<String>,
        allowed_refs: Vec<String>,
    ) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("pluxa-hub/0.2")
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            api_base: api_base.trim_end_matches('/').to_string(),
            token,
            allowed_repos,
            allowed_workflows,
            allowed_refs,
            http,
        }
    }

    fn allowed_repo(&self, repo: &str) -> bool {
        !self.allowed_repos.is_empty() && self.allowed_repos.iter().any(|r| r == repo)
    }

    fn allowed_workflow(&self, workflow: &str) -> bool {
        !self.allowed_workflows.is_empty() && self.allowed_workflows.iter().any(|w| w == workflow)
    }

    fn allowed_ref(&self, rev: &str) -> bool {
        self.allowed_refs.is_empty() || self.allowed_refs.iter().any(|r| r == rev)
    }
}

fn csv_env(name: &str) -> Vec<String> {
    std::env::var(name)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !name.is_empty()
        && !name.contains('/')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn valid_workflow(workflow: &str) -> bool {
    !workflow.is_empty()
        && workflow.len() <= 128
        && !workflow.contains('/')
        && !workflow.contains("..")
        && workflow
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub fn valid_sha(rev: &str) -> bool {
    rev.len() == 40
        && rev
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[async_trait]
impl Provider for GitHub {
    fn name(&self) -> &'static str {
        "github"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            version: "github-actions-v1".to_string(),
            cancel: true,
            artifacts: true,
        }
    }

    fn validate(&self, req: &SubmitRequest) -> Result<()> {
        ensure!(valid_repo(&req.target), "Invalid repository target");
        ensure!(self.allowed_repo(&req.target), "Repository target is not allowed");
        ensure!(valid_workflow(&req.workflow), "Invalid workflow file");
        ensure!(self.allowed_workflow(&req.workflow), "Workflow is not allowed");
        ensure!(
            valid_sha(&req.revision),
            "Revision must be a pinned 40-character lowercase commit SHA"
        );
        ensure!(self.allowed_ref(&req.revision), "Revision is not allowed");
        Ok(())
    }

    async fn submit(&self, req: &SubmitRequest) -> Result<SubmitOutcome> {
        self.validate(req)?;
        let url = format!(
            "{}/repos/{}/actions/workflows/{}/dispatches",
            self.api_base, req.target, req.workflow
        );
        let resp = match self
            .http
            .post(&url)
            .bearer_auth(&self.token)
            .header("accept", "application/vnd.github+json")
            .json(&json!({
                "ref": req.revision,
                "inputs": {
                    "pluxa_correlation": req.correlation,
                }
            }))
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return Ok(SubmitOutcome::Ambiguous),
        };

        match resp.status() {
            StatusCode::NO_CONTENT | StatusCode::OK => {
                let id = resp
                    .json::<Value>()
                    .await
                    .ok()
                    .and_then(|v| v.get("workflow_run_id").and_then(Value::as_u64))
                    .map(|id| id.to_string());
                Ok(SubmitOutcome::Accepted { external_id: id })
            }
            StatusCode::TOO_MANY_REQUESTS => Ok(SubmitOutcome::Throttled),
            status if status.is_server_error() => Ok(SubmitOutcome::Ambiguous),
            status => {
                let text = resp.text().await.unwrap_or_default();
                Ok(SubmitOutcome::Rejected(format!("HTTP {status}: {text}")))
            }
        }
    }

    async fn reconcile(&self, req: &SubmitRequest) -> Result<Option<(String, RunState)>> {
        let url = format!(
            "{}/repos/{}/actions/runs?event=workflow_dispatch&head_sha={}&per_page=20",
            self.api_base, req.target, req.revision
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&self.token)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        if resp.status() == StatusCode::TOO_MANY_REQUESTS {
            return Err(anyhow!("GitHub API throttled"));
        }
        ensure!(
            resp.status().is_success(),
            "GitHub reconcile returned HTTP {}",
            resp.status()
        );
        let body: Value = resp.json().await?;
        let runs = body
            .get("workflow_runs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for run in runs {
            let sha_ok = run.get("head_sha").and_then(Value::as_str) == Some(&req.revision);
            let title = run
                .get("display_title")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let name = run.get("name").and_then(Value::as_str).unwrap_or_default();
            let corr_ok = title.contains(&req.correlation) || name.contains(&req.correlation);
            if sha_ok && corr_ok {
                if let Some(id) = run.get("id").and_then(Value::as_u64) {
                    return Ok(Some((id.to_string(), map_run(&run))));
                }
            }
        }
        Ok(None)
    }

    async fn status(&self, target: &str, external_id: &str) -> Result<RunState> {
        let url = format!("{}/repos/{target}/actions/runs/{external_id}", self.api_base);
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&self.token)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        if resp.status() == StatusCode::TOO_MANY_REQUESTS {
            return Err(anyhow!("GitHub API throttled"));
        }
        ensure!(
            resp.status().is_success(),
            "GitHub status returned HTTP {}",
            resp.status()
        );
        let run: Value = resp.json().await?;
        Ok(map_run(&run))
    }

    async fn cancel(&self, target: &str, external_id: &str) -> Result<bool> {
        let url = format!(
            "{}/repos/{target}/actions/runs/{external_id}/cancel",
            self.api_base
        );
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.token)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        Ok(matches!(
            resp.status(),
            StatusCode::ACCEPTED | StatusCode::OK | StatusCode::CONFLICT
        ))
    }

    async fn artifacts(&self, target: &str, external_id: &str) -> Result<Vec<RemoteArtifact>> {
        let url = format!(
            "{}/repos/{target}/actions/runs/{external_id}/artifacts",
            self.api_base
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&self.token)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "GitHub artifacts returned HTTP {}",
            resp.status()
        );
        let body: Value = resp.json().await?;
        let items = body
            .get("artifacts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for item in items {
            let expired = item.get("expired").and_then(Value::as_bool).unwrap_or(false);
            if expired {
                continue;
            }
            let Some(id) = item.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let Some(name) = item.get("name").and_then(Value::as_str) else {
                continue;
            };
            let size = item.get("size_in_bytes").and_then(Value::as_i64).unwrap_or(0);
            let url = item
                .get("archive_download_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            out.push(RemoteArtifact {
                id: id.to_string(),
                name: name.to_string(),
                size,
                url,
            });
        }
        Ok(out)
    }

    async fn download(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>> {
        ensure!(
            url.starts_with(&self.api_base),
            "Artifact URL must stay on the configured GitHub API host"
        );
        let resp = self
            .http
            .get(url)
            .bearer_auth(&self.token)
            .header("accept", "application/vnd.github+json")
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "GitHub artifact download returned HTTP {}",
            resp.status()
        );
        if let Some(len) = resp.content_length() {
            ensure!(
                len <= max_bytes as u64,
                "Remote artifact exceeds maximum allowed size"
            );
        }
        let bytes = resp.bytes().await?;
        ensure!(
            bytes.len() <= max_bytes,
            "Remote artifact exceeds maximum allowed size"
        );
        Ok(bytes.to_vec())
    }
}

fn map_run(run: &Value) -> RunState {
    let status = run.get("status").and_then(Value::as_str).unwrap_or("");
    let conclusion = run.get("conclusion").and_then(Value::as_str).unwrap_or("");
    match status {
        "completed" => match conclusion {
            "success" => RunState::Completed,
            "cancelled" => RunState::Cancelled,
            _ => RunState::Failed,
        },
        "in_progress" => RunState::Running,
        _ => RunState::Queued,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::State,
        routing::{get, post},
        Json, Router,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use tokio::net::TcpListener;

    #[derive(Default)]
    struct MockGitHub {
        dispatches: AtomicUsize,
        throttle_next: AtomicUsize,
    }

    async fn dispatch_handler(State(state): State<Arc<MockGitHub>>) -> StatusCode {
        if state.throttle_next.swap(0, Ordering::SeqCst) == 1 {
            return StatusCode::TOO_MANY_REQUESTS;
        }
        state.dispatches.fetch_add(1, Ordering::SeqCst);
        StatusCode::BAD_GATEWAY
    }

    async fn runs_handler() -> Json<Value> {
        let sha = "a".repeat(40);
        Json(json!({
            "workflow_runs": [
                { "id": 100, "head_sha": sha, "display_title": "unrelated-run", "status": "completed", "conclusion": "success" },
                { "id": 101, "head_sha": sha, "display_title": "pluxa-corr-1", "status": "in_progress", "conclusion": null }
            ]
        }))
    }

    async fn cancel_handler() -> StatusCode {
        StatusCode::ACCEPTED
    }

    #[tokio::test]
    async fn validates_target_revision_reconciles_correlation_and_handles_throttle() {
        let mock = Arc::new(MockGitHub::default());
        let app = Router::new()
            .route(
                "/repos/acme/app/actions/workflows/pluxa-smoke.yml/dispatches",
                post(dispatch_handler),
            )
            .route("/repos/acme/app/actions/runs", get(runs_handler))
            .route("/repos/acme/app/actions/runs/101/cancel", post(cancel_handler))
            .route("/repos/acme/app/actions/artifacts/55/zip", get(|| async { "artifact-bytes" }))
            .with_state(mock.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let gh = GitHub::new(
            format!("http://{addr}"),
            "ghp_test".into(),
            vec!["acme/app".into()],
        );
        let sha = "a".repeat(40);

        let forbidden_repo = SubmitRequest {
            target: "evil/repo".into(),
            workflow: "pluxa-smoke.yml".into(),
            revision: sha.clone(),
            correlation: "pluxa-corr-1".into(),
        };
        assert!(gh.validate(&forbidden_repo).is_err());

        let forbidden_wf = SubmitRequest {
            target: "acme/app".into(),
            workflow: "ci.yml".into(),
            revision: sha.clone(),
            correlation: "pluxa-corr-1".into(),
        };
        assert!(gh.validate(&forbidden_wf).is_err());

        let unpinned = SubmitRequest {
            target: "acme/app".into(),
            workflow: "pluxa-smoke.yml".into(),
            revision: "main".into(),
            correlation: "pluxa-corr-1".into(),
        };
        assert!(gh.validate(&unpinned).is_err());

        let req = SubmitRequest {
            target: "acme/app".into(),
            workflow: "pluxa-smoke.yml".into(),
            revision: sha,
            correlation: "pluxa-corr-1".into(),
        };

        mock.throttle_next.store(1, Ordering::SeqCst);
        assert_eq!(gh.submit(&req).await.unwrap(), SubmitOutcome::Throttled);

        assert_eq!(gh.submit(&req).await.unwrap(), SubmitOutcome::Ambiguous);
        assert_eq!(
            gh.reconcile(&req).await.unwrap(),
            Some(("101".into(), RunState::Running))
        );
        assert!(gh.cancel("acme/app", "101").await.unwrap());
        assert!(gh.download("https://evil.example/zip", 1024).await.is_err());
        assert!(gh
            .download(&format!("http://{addr}/repos/acme/app/actions/artifacts/55/zip"), 4)
            .await
            .is_err());
        assert_eq!(
            gh.download(&format!("http://{addr}/repos/acme/app/actions/artifacts/55/zip"), 64)
                .await
                .unwrap(),
            b"artifact-bytes"
        );
    }
}
