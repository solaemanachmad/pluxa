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

    let mut registered_device = None;

    let (signal, mut stopped) = oneshot::channel::<bool>();
    let mut signal = Some(signal);

    let send_task = tokio::spawn(async move {
        let mut watch_shutdown = true;
        loop {
            let frame = tokio::select! {
                biased;
                result = &mut stopped, if watch_shutdown => match result {
                    Ok(revoked) => {
                        if let Ok(payload) = serde_json::to_string(&Frame::AgentStop { revoked }) {
                            let _ = tokio::time::timeout(std::time::Duration::from_secs(3),
                                ws_tx.send(Message::Text(payload))).await;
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
                let session = match state
                    .registry
                    .register_connection(owner_id, info, tx.clone(), shutdown)
                    .await
                {
                    Ok(session) => session,
                    Err(error) => {
                        warn!("Registration rejected: {}", error);
                        break;
                    }
                };
                registered_device = Some((dev_id.clone(), session));

                let _ = tx.try_send(Frame::Registered {
                    ok: true,
                    message: format!("Connected to Pluxa Hub as '{}'", dev_id),
                });
            }
            Frame::Output { call_id, ok, data } => {
                if let Some((_, session)) = &registered_device {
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

    if let Some((dev_id, session)) = registered_device {
        info!("Device disconnected: '{}'", dev_id);
        state.registry.unregister_session(&dev_id, session).await;
    }

    send_task.abort();
}
