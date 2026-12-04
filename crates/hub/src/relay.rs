use crate::auth;
use crate::AppState;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::IntoResponse,
};
use futures::{SinkExt, StreamExt};
use proto::Frame;
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

/// WebSocket upgrade endpoint `/ws/agent` where PC agents connect outbound to Oracle Cloud.
pub async fn agent_ws(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_agent_socket(socket, state))
}

async fn handle_agent_socket(socket: WebSocket, state: AppState) {
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (tx, mut rx) = mpsc::channel::<Frame>(64);

    let mut registered_device: Option<(String, String, uuid::Uuid)> = None;

    let (signal, mut stopped) = oneshot::channel::<bool>();
    let mut signal = Some(signal);
    let (ack_tx, ack_rx) = oneshot::channel::<()>();
    let mut ack_tx = Some(ack_tx);

    let send_task = tokio::spawn(async move {
        let mut watch_shutdown = true;
        let mut ack_rx = Some(ack_rx);
        loop {
            let frame = tokio::select! {
                biased;
                result = &mut stopped, if watch_shutdown => match result {
                    Ok(revoked) => {
                        if let Ok(payload) = serde_json::to_string(&Frame::AgentStop { revoked }) {
                            let _ = tokio::time::timeout(std::time::Duration::from_secs(3),
                                ws_tx.send(Message::Text(payload))).await;
                        }
                        if let Some(rx) = ack_rx.take() {
                            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), rx).await;
                        }
                        let _ = tokio::time::timeout(std::time::Duration::from_secs(3),
                            ws_tx.send(Message::Close(None))).await;
                        break;
                    }
                    Err(_) => {
                        watch_shutdown = false;
                        continue;
                    }
                },
                frame = rx.recv() => frame,
            };
            let Some(frame) = frame else {
                break;
            };
            if let Ok(payload) = serde_json::to_string(&frame) {
                if ws_tx.send(Message::Text(payload)).await.is_err() {
                    break;
                }
            }
        }
    });

    while let Some(Ok(msg)) = ws_rx.next().await {
        let text = match msg {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };

        let frame: Frame = match serde_json::from_str(&text) {
            Ok(f) => f,
            Err(e) => {
                warn!("Invalid frame from agent: {}", e);
                continue;
            }
        };

        match frame {
            Frame::Register { token, mut info } => {
                if registered_device.is_some() {
                    break;
                }
                let Some(owner_id) = auth::verify_agent_token(
                    &token,
                    &info.device_id,
                    info.mode,
                    &state.db,
                    &state.config.master_token,
                )
                .await
                else {
                    if let Some((revoked_owner, stop_acked)) =
                        auth::verify_revoked_agent_token(&token, &info.device_id, info.mode, &state.db)
                            .await
                    {
                        warn!(
                            "Revoked device '{}' reconnected (stop_acked={}); sending AgentStop",
                            info.device_id, stop_acked
                        );
                        let _ = tx.try_send(Frame::AgentStop { revoked: true });
                        let deadline =
                            tokio::time::Instant::now() + std::time::Duration::from_secs(3);
                        while let Ok(Some(Ok(msg))) =
                            tokio::time::timeout_at(deadline, ws_rx.next()).await
                        {
                            let text = match msg {
                                Message::Text(t) => t,
                                Message::Close(_) => break,
                                _ => continue,
                            };
                            if let Ok(Frame::AgentStopAck { .. }) =
                                serde_json::from_str::<Frame>(&text)
                            {
                                if let Err(err) = state
                                    .db
                                    .acknowledge_device_stop(&revoked_owner, &info.device_id)
                                    .await
                                {
                                    warn!(
                                        %err,
                                        "Failed to record revoked device stop acknowledgement"
                                    );
                                }
                                break;
                            }
                        }
                        let _ = tx.try_send(Frame::Registered {
                            ok: false,
                            message: "Unauthorized or revoked device token. Pair device again."
                                .to_string(),
                        });
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        break;
                    }
                    warn!(
                        "Rejected unauthorized/revoked token for device '{}'",
                        info.device_id
                    );
                    let _ = tx.try_send(Frame::Registered {
                        ok: false,
                        message: "Unauthorized or revoked device token. Pair device again."
                            .to_string(),
                    });
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    break;
                };

                let dev_id = info.device_id.clone();
                if let Some(saved_name) = state.db.get_device_name(&dev_id, &owner_id).await {
                    info.name = saved_name;
                } else if info.name.trim().is_empty() {
                    info.name = dev_id.clone();
                }

                info!(
                    "Device registered: '{}' (name='{}') owner='{}' ({}/{}, mode: {:?}, container: {})",
                    dev_id, info.name, owner_id, info.os, info.arch, info.mode, info.container
                );
                let supports_stop = info
                    .modules
                    .iter()
                    .any(|module| matches!(module.as_str(), "pty-systemd-v1" | "pty-conpty-v1"));
                let shutdown = if supports_stop { signal.take() } else { None };
                let agent_instance = info.agent_instance.clone();
                let session = match state
                    .registry
                    .register_connection(owner_id.clone(), info, tx.clone(), shutdown)
                    .await
                {
                    Ok(session) => session,
                    Err(error) => {
                        warn!("Registration rejected: {}", error);
                        break;
                    }
                };
                if let Some(instance) = agent_instance.as_deref() {
                    if let Err(err) = state
                        .db
                        .interrupt_device_transfers(&owner_id, &dev_id, instance)
                        .await
                    {
                        warn!(%err, "Failed to interrupt stale agent transfers");
                    }
                }
                registered_device = Some((dev_id.clone(), owner_id, session));

                let _ = tx.try_send(Frame::Registered {
                    ok: true,
                    message: format!("Connected to Pluxa Hub as '{}'", dev_id),
                });
            }
            Frame::AgentStopAck { revoked } => {
                if revoked {
                    if let Some((dev_id, owner_id, _)) = &registered_device {
                        if let Err(err) = state.db.acknowledge_device_stop(owner_id, dev_id).await {
                            warn!(%err, "Failed to record online device stop acknowledgement");
                        }
                    }
                }
                if let Some(done) = ack_tx.take() {
                    let _ = done.send(());
                }
                break;
            }
            Frame::Output { call_id, ok, data } => {
                if let Some((_, _, session)) = &registered_device {
                    state
                        .registry
                        .complete_call(*session, &call_id, ok, data)
                        .await;
                }
            }
            Frame::Ping => {
                let _ = tx.try_send(Frame::Pong);
            }
            _ => {}
        }
    }

    if let Some((dev_id, _, session)) = registered_device {
        info!("Device disconnected: '{}'", dev_id);
        state.registry.unregister_session(&dev_id, session).await;
    }

    send_task.abort();
}
