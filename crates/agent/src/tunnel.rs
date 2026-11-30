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

/// Keeps a persistent outbound WebSocket tunnel from the local PC to the Oracle Cloud Hub.
/// Automatically reconnects if the internet drops or the Hub restarts.
pub async fn run_forever(
    hub_ws_url: String,
    token: String,
    info: DeviceInfo,
    guard: Guard,
    host: Arc<ModuleHost>,
) {
    loop {
        match connect_once(&hub_ws_url, &token, &info, &guard, &host).await {
            Ok(_) => warn!("Disconnected from Hub. Reconnecting in 4s..."),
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
) -> Result<()> {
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
                            return Ok(());
                        }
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

    Ok(())
}
