use crate::guard::Guard;
use crate::modules::ModuleHost;
use anyhow::Result;
use futures::{SinkExt, StreamExt};
use proto::{DeviceInfo, Frame};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{error, info, warn};
use uuid::Uuid;

const MAX_CONCURRENT_TOOLS: usize = 8;
const MAX_QUEUED_TOOLS: usize = 32;
const BACKOFF_BASE_MS: u64 = 2_000;
const BACKOFF_MAX_MS: u64 = 30_000;

pub enum TunnelExit {
    Disconnected,
    AuthRejected,
    Replaced,
}

/// Computes exponential reconnect backoff capped at 30s with +/-25% jitter.
fn reconnect_delay(attempt: u32, jitter_seed: u64) -> Duration {
    let shift = attempt.min(4);
    let base_ms = (BACKOFF_BASE_MS.saturating_mul(1u64 << shift)).min(BACKOFF_MAX_MS);
    let spread = base_ms / 4; // +/- 25%
    let min_ms = base_ms.saturating_sub(spread);
    let span = (spread * 2).max(1);
    let offset = jitter_seed % span;
    Duration::from_millis((min_ms + offset).min(BACKOFF_MAX_MS))
}

/// Keeps a persistent outbound WebSocket tunnel from the local PC to the Oracle Cloud Hub.
/// Automatically reconnects with exponential backoff and jitter if the internet drops or the Hub restarts.
/// Returns `TunnelExit::AuthRejected` if the Hub explicitly rejected the device token.
pub async fn run_until_rejected(
    hub_ws_url: String,
    token: String,
    info: DeviceInfo,
    guard: Guard,
    host: Arc<ModuleHost>,
) -> TunnelExit {
    let mut attempt: u32 = 0;
    loop {
        let started = Instant::now();
        match connect_once(&hub_ws_url, &token, &info, &guard, &host).await {
            Ok(exit @ (TunnelExit::AuthRejected | TunnelExit::Replaced)) => {
                host.stop_sessions().await;
                return exit;
            }
            Ok(TunnelExit::Disconnected) => {
                if started.elapsed() >= Duration::from_secs(10) {
                    attempt = 0;
                }
                let delay = reconnect_delay(attempt, Uuid::new_v4().as_u128() as u64);
                warn!(
                    "Disconnected from Hub. Reconnecting in {:.1}s...",
                    delay.as_secs_f64()
                );
                attempt = attempt.saturating_add(1);
                tokio::time::sleep(delay).await;
            }
            Err(e) => {
                let delay = reconnect_delay(attempt, Uuid::new_v4().as_u128() as u64);
                error!(
                    "Tunnel connection error: {}. Retrying in {:.1}s...",
                    e,
                    delay.as_secs_f64()
                );
                attempt = attempt.saturating_add(1);
                tokio::time::sleep(delay).await;
            }
        }
    }
}

async fn connect_once(
    hub_ws_url: &str,
    token: &str,
    info: &DeviceInfo,
    guard: &Guard,
    host: &Arc<ModuleHost>,
) -> Result<TunnelExit> {
    info!("Connecting outbound tunnel to {} ...", hub_ws_url);
    let (ws_stream, _) = connect_async(hub_ws_url).await?;
    let (mut ws_tx, mut ws_rx) = ws_stream.split();

    // Send registration frame
    let reg = Frame::Register {
        token: token.to_string(),
        info: info.clone(),
    };
    ws_tx
        .send(Message::Text(serde_json::to_string(&reg)?))
        .await?;

    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_TOOLS));
    let (result_tx, mut result_rx) = mpsc::channel::<Frame>(MAX_QUEUED_TOOLS * 2);
    let mut in_flight: JoinSet<()> = JoinSet::new();

    let exit = loop {
        // Reap any completed task handles so `in_flight.len()` reflects live work accurately.
        while in_flight.try_join_next().is_some() {}

        tokio::select! {
            biased;
            maybe_msg = ws_rx.next() => {
                let Some(msg) = maybe_msg else {
                    break TunnelExit::Disconnected;
                };
                let msg = match msg {
                    Ok(m) => m,
                    Err(e) => {
                        in_flight.abort_all();
                        return Err(e.into());
                    }
                };
                match msg {
                    Message::Text(text) => {
                        let frame: Frame = match serde_json::from_str(&text) {
                            Ok(f) => f,
                            Err(e) => {
                                warn!("Ignored invalid frame: {}", e);
                                continue;
                            }
                        };

                        match frame {
                            Frame::Registered { ok, message } => {
                                if ok {
                                    info!("Hub Confirmed: {}", message);
                                } else {
                                    error!("Hub Rejected Registration: {}", message);
                                    break TunnelExit::AuthRejected;
                                }
                            }
                            Frame::AgentStop { revoked } => {
                                in_flight.abort_all();
                                host.stop_sessions().await;
                                if let Ok(payload) = serde_json::to_string(&Frame::AgentStopAck { revoked }) {
                                    let _ = ws_tx.send(Message::Text(payload)).await;
                                }
                                let _ = ws_tx.send(Message::Close(None)).await;
                                break if revoked {
                                    TunnelExit::AuthRejected
                                } else {
                                    TunnelExit::Replaced
                                };
                            }
                            Frame::Ping => {
                                ws_tx
                                    .send(Message::Text(serde_json::to_string(&Frame::Pong)?))
                                    .await?;
                            }
                            Frame::Invoke {
                                call_id,
                                tool,
                                args,
                            } => {
                                if in_flight.len() >= MAX_QUEUED_TOOLS {
                                    warn!(
                                        "Rejecting tool '{}' (call_id: {}): too many concurrent calls",
                                        tool, call_id
                                    );
                                    let busy = Frame::Output {
                                        call_id,
                                        ok: false,
                                        data: json!({ "error": "Agent is busy: concurrent tool limit reached" }),
                                    };
                                    ws_tx
                                        .send(Message::Text(serde_json::to_string(&busy)?))
                                        .await?;
                                    continue;
                                }
                                let host = Arc::clone(host);
                                let guard = guard.clone();
                                let sem = Arc::clone(&semaphore);
                                let tx = result_tx.clone();
                                in_flight.spawn(async move {
                                    let Ok(_permit) = sem.acquire_owned().await else {
                                        return;
                                    };
                                    info!("Executing tool '{}' (call_id: {})", tool, call_id);
                                    let res = host.dispatch(&tool, args, &guard).await;
                                    let out_frame = match res {
                                        Ok(data) => Frame::Output {
                                            call_id,
                                            ok: true,
                                            data,
                                        },
                                        Err(err) => Frame::Output {
                                            call_id,
                                            ok: false,
                                            data: json!({ "error": err.to_string() }),
                                        },
                                    };
                                    let _ = tx.send(out_frame).await;
                                });
                            }
                            _ => {}
                        }
                    }
                    Message::Ping(payload) => {
                        ws_tx.send(Message::Pong(payload)).await?;
                    }
                    Message::Close(_) => break TunnelExit::Disconnected,
                    _ => {}
                }
            }
            Some(out_frame) = result_rx.recv() => {
                ws_tx
                    .send(Message::Text(serde_json::to_string(&out_frame)?))
                    .await?;
            }
        }
    };

    in_flight.abort_all();
    Ok(exit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::Module;
    use async_trait::async_trait;
    use proto::{AccessMode, ToolSpec};
    use serde_json::Value;
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_async;

    fn test_device() -> DeviceInfo {
        DeviceInfo {
            device_id: "test-agent".into(),
            agent_instance: None,
            name: "test-agent".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            hostname: "localhost".into(),
            mode: AccessMode::Readonly,
            workspace: "/tmp".into(),
            container: true,
            modules: vec![],
            tools: vec![],
        }
    }

    struct SlowTestModule;

    #[async_trait]
    impl Module for SlowTestModule {
        fn name(&self) -> &'static str {
            "slow_test"
        }

        fn tools(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "slow_op".into(),
                description: "Sleeps for testing control-frame responsiveness".into(),
                input_schema: json!({ "type": "object", "properties": {} }),
                annotations: None,
            }]
        }

        async fn execute(&self, _tool: &str, _args: Value, _guard: &Guard) -> Result<Value> {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok(json!({ "done": true }))
        }
    }

    #[tokio::test]
    async fn agent_stop_sends_ack_and_exits_with_expected_reason() {
        for (revoked, expected_auth_rejected) in [(true, true), (false, false)] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();

            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut ws = accept_async(stream).await.unwrap();
                let reg = ws.next().await.unwrap().unwrap();
                let Message::Text(reg_text) = reg else {
                    panic!("expected Register text frame");
                };
                assert!(matches!(
                    serde_json::from_str::<Frame>(&reg_text).unwrap(),
                    Frame::Register { .. }
                ));

                let stop = serde_json::to_string(&Frame::AgentStop { revoked }).unwrap();
                ws.send(Message::Text(stop)).await.unwrap();

                let ack = ws.next().await.unwrap().unwrap();
                let Message::Text(ack_text) = ack else {
                    panic!("expected AgentStopAck text frame");
                };
                assert!(matches!(
                    serde_json::from_str::<Frame>(&ack_text).unwrap(),
                    Frame::AgentStopAck { revoked: r } if r == revoked
                ));
            });

            let url = format!("ws://{}/ws/agent", addr);
            let guard = Guard::new(AccessMode::Readonly, std::path::PathBuf::from("/tmp")).unwrap();
            let host = Arc::new(ModuleHost::default_modules());
            let exit = connect_once(&url, "tok", &test_device(), &guard, &host)
                .await
                .unwrap();

            assert_eq!(
                matches!(exit, TunnelExit::AuthRejected),
                expected_auth_rejected
            );
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn ping_and_agent_stop_are_not_blocked_by_running_tool() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(stream).await.unwrap();

            // 1. Read Register
            let _ = ws.next().await.unwrap().unwrap();

            // 2. Dispatch a 10-second tool call
            let invoke = serde_json::to_string(&Frame::Invoke {
                call_id: "slow-1".into(),
                tool: "slow_op".into(),
                args: json!({}),
            })
            .unwrap();
            ws.send(Message::Text(invoke)).await.unwrap();

            // 3. Immediately send Ping and verify Pong arrives within 500ms (not blocked 10s!)
            let ping = serde_json::to_string(&Frame::Ping).unwrap();
            ws.send(Message::Text(ping)).await.unwrap();
            let pong_msg = tokio::time::timeout(Duration::from_millis(500), ws.next())
                .await
                .expect("Pong must not be blocked by running tool")
                .unwrap()
                .unwrap();
            let Message::Text(pong_text) = pong_msg else {
                panic!("expected Pong text frame");
            };
            assert!(matches!(
                serde_json::from_str::<Frame>(&pong_text).unwrap(),
                Frame::Pong
            ));

            // 4. Send AgentStop(revoked=true) while slow tool is still running and verify immediate Ack!
            let stop = serde_json::to_string(&Frame::AgentStop { revoked: true }).unwrap();
            ws.send(Message::Text(stop)).await.unwrap();
            let ack_msg = tokio::time::timeout(Duration::from_millis(500), ws.next())
                .await
                .expect("AgentStopAck must not be blocked by running tool")
                .unwrap()
                .unwrap();
            let Message::Text(ack_text) = ack_msg else {
                panic!("expected AgentStopAck text frame");
            };
            assert!(matches!(
                serde_json::from_str::<Frame>(&ack_text).unwrap(),
                Frame::AgentStopAck { revoked: true }
            ));
        });

        let url = format!("ws://{}/ws/agent", addr);
        let guard = Guard::new(AccessMode::Full, std::path::PathBuf::from("/tmp")).unwrap();
        let host = Arc::new(ModuleHost::from_modules(vec![Arc::new(SlowTestModule)]));
        let started = Instant::now();
        let exit = connect_once(&url, "tok", &test_device(), &guard, &host)
            .await
            .unwrap();

        assert!(matches!(exit, TunnelExit::AuthRejected));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "Tunnel exit took too long ({:?}); slow tool blocked shutdown",
            started.elapsed()
        );
        server.await.unwrap();
    }

    #[test]
    fn reconnect_backoff_scales_with_cap_and_jitter() {
        let d0_lo = reconnect_delay(0, 0);
        let d0_hi = reconnect_delay(0, 999);
        assert!(d0_lo >= Duration::from_millis(1500) && d0_lo <= Duration::from_millis(2500));
        assert!(d0_hi >= Duration::from_millis(1500) && d0_hi <= Duration::from_millis(2500));
        assert_ne!(d0_lo, d0_hi);

        let d_cap = reconnect_delay(10, 50_000);
        assert!(d_cap <= Duration::from_millis(BACKOFF_MAX_MS));
        assert!(d_cap >= Duration::from_millis(22_500));
    }
}
