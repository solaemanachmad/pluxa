use crate::guard::Guard;
use crate::modules::ModuleHost;
use anyhow::Result;
use futures::{SinkExt, StreamExt};
use proto::{DeviceInfo, Frame};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{error, info, warn};

pub enum TunnelExit {
    Disconnected,
    AuthRejected,
    Replaced,
}

/// Keeps a persistent outbound WebSocket tunnel from the local PC to the Oracle Cloud Hub.
/// Automatically reconnects if the internet drops or the Hub restarts.
/// Returns `TunnelExit::AuthRejected` if the Hub explicitly rejected the device token.
pub async fn run_until_rejected(
    hub_ws_url: String,
    token: String,
    info: DeviceInfo,
    guard: Guard,
    host: Arc<ModuleHost>,
) -> TunnelExit {
    loop {
        match connect_once(&hub_ws_url, &token, &info, &guard, &host).await {
            Ok(exit @ (TunnelExit::AuthRejected | TunnelExit::Replaced)) => {
                host.stop_sessions().await;
                return exit;
            }
            Ok(TunnelExit::Disconnected) => warn!("Disconnected from Hub. Reconnecting in 4s..."),
            Err(e) => error!("Tunnel connection error: {}. Retrying in 5s...", e),
        }
        tokio::time::sleep(Duration::from_secs(4)).await;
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

    while let Some(msg) = ws_rx.next().await {
        let msg = msg?;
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
                            return Ok(TunnelExit::AuthRejected);
                        }
                    }
                    Frame::AgentStop { revoked } => {
                        host.stop_sessions().await;
                        if let Ok(payload) = serde_json::to_string(&Frame::AgentStopAck { revoked }) {
                            let _ = ws_tx.send(Message::Text(payload)).await;
                        }
                        let _ = ws_tx.send(Message::Close(None)).await;
                        return Ok(if revoked {
                            TunnelExit::AuthRejected
                        } else {
                            TunnelExit::Replaced
                        });
                    }
                    Frame::Invoke {
                        call_id,
                        tool,
                        args,
                    } => {
                        info!("Executing tool '{}' (call_id: {})", tool, call_id);
                        let res = host.dispatch(&tool, args, guard).await;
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
                        ws_tx
                            .send(Message::Text(serde_json::to_string(&out_frame)?))
                            .await?;
                    }
                    Frame::Ping => {
                        ws_tx
                            .send(Message::Text(serde_json::to_string(&Frame::Pong)?))
                            .await?;
                    }
                    _ => {}
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    Ok(TunnelExit::Disconnected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::AccessMode;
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
}
