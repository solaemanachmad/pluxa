use anyhow::{anyhow, Result};
use proto::AccessMode;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;
use tracing::{info, warn};

#[derive(Deserialize)]
struct PairStartResp {
    code: String,
    approve_url: String,
    claim_secret: String,
}

#[derive(Deserialize)]
struct PairPollResp {
    approved: bool,
    token: Option<String>,
}

fn token_cache_path(device_id: &str) -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base)
        .join(".pluxa")
        .join(format!("{device_id}.token"))
}

fn save_token(path: &std::path::Path, token: &str) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(token.as_bytes())
}

pub fn clear_saved_token(device_id: &str) {
    let cache_file = token_cache_path(device_id);
    if cache_file.exists() {
        let _ = std::fs::remove_file(&cache_file);
    }
}

/// Obtains a valid device token: from CLI flag, saved cache, or interactive browser pairing flow.
pub async fn acquire_token(
    hub_ws_url: &str,
    device_id: &str,
    os: &str,
    mode: AccessMode,
    explicit_token: Option<String>,
    ephemeral: bool,
) -> Result<String> {
    if let Some(t) = explicit_token {
        if !t.trim().is_empty() {
            return Ok(t);
        }
    }

    let cache_file = token_cache_path(device_id);
    if !ephemeral && cache_file.exists() {
        if let Ok(saved) = std::fs::read_to_string(&cache_file) {
            let trimmed = saved.trim().to_string();
            if !trimmed.is_empty() {
                info!("Loaded saved device token from {}", cache_file.display());
                return Ok(trimmed);
            }
        }
    }

    let http_base = hub_ws_url
        .replace("wss://", "https://")
        .replace("ws://", "http://")
        .trim_end_matches("/ws/agent")
        .to_string();

    let client = reqwest::Client::new();
    let req_url = format!("{}/api/pair/request", http_base);
    let mut last_err = None;
    let mut response = None;
    for attempt in 1..=3 {
        match client
            .post(&req_url)
            .json(&json!({
                "device_id": device_id,
                "os": os,
                "mode": mode,
            }))
            .send()
            .await
        {
            Ok(resp) => {
                response = Some(resp);
                break;
            }
            Err(err) => {
                warn!("Pairing request attempt {attempt}/3 failed: {err}");
                last_err = Some(err);
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            }
        }
    }
    let response = match response {
        Some(r) => r,
        None => return Err(last_err.unwrap().into()),
    };
    if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(anyhow!("Pairing is rate limited. Wait one minute before restarting the agent."));
    }
    let resp: PairStartResp = response.error_for_status()?.json().await?;

    println!("\n========================================================");
    println!("  PLUXA — DEVICE PAIRING AUTHORIZATION");
    println!("  Device Name : {}", device_id);
    println!("  Access Mode : {}", mode.as_str());
    println!("  Pairing Code: {}", resp.code);
    println!("  Approve at  : {}", resp.approve_url);
    println!("========================================================\n");

    let poll_url = format!("{}/api/pair/poll/{}", http_base, resp.code);
    for _ in 0..150 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if let Ok(r) = client
            .get(&poll_url)
            .header("x-pluxa-pair-claim", &resp.claim_secret)
            .send()
            .await
        {
            if let Ok(p) = r.json::<PairPollResp>().await {
                if p.approved {
                    if let Some(tok) = p.token {
                        info!("Device pairing approved!");
                        if !ephemeral {
                            if let Err(error) = save_token(&cache_file, &tok) {
                                tracing::warn!(%error, "Could not cache device token");
                            }
                        }
                        return Ok(tok);
                    }
                }
            }
        }
    }

    Err(anyhow!("Pairing timed out waiting for approval"))
}
