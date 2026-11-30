use anyhow::{anyhow, Result};
use proto::{DeviceInfo, Frame};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, RwLock};
use uuid::Uuid;

struct ConnectedDevice {
    info: DeviceInfo,
    tx: mpsc::UnboundedSender<Frame>,
}

/// Manages all connected PC agents and pending RPC tool calls across devices.
#[derive(Clone, Default)]
pub struct Registry {
    devices: Arc<RwLock<HashMap<String, ConnectedDevice>>>,
    pending_calls: Arc<RwLock<HashMap<String, oneshot::Sender<(bool, Value)>>>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register(&self, info: DeviceInfo, tx: mpsc::UnboundedSender<Frame>) {
        let id = info.device_id.clone();
        self.devices
            .write()
            .await
            .insert(id, ConnectedDevice { info, tx });
    }

    pub async fn unregister(&self, device_id: &str) {
        self.devices.write().await.remove(device_id);
    }

    pub async fn list_devices(&self) -> Vec<DeviceInfo> {
        self.devices
            .read()
            .await
            .values()
            .map(|d| d.info.clone())
            .collect()
    }

    pub async fn get_device(&self, device_id: &str) -> Option<DeviceInfo> {
        self.devices
            .read()
            .await
            .get(device_id)
            .map(|d| d.info.clone())
    }

    /// Dispatches a tool call to a specific PC agent and awaits the result.
    pub async fn invoke_on_device(
        &self,
        device_id: &str,
        tool: &str,
        args: Value,
        timeout_secs: u64,
    ) -> Result<(bool, Value)> {
        let tx = {
            let devices = self.devices.read().await;
            let dev = devices.get(device_id).ok_or_else(|| {
                anyhow!(
                    "Device '{}' is not currently connected. Use 'list_devices' to check online PCs.",
                    device_id
                )
            })?;
            dev.tx.clone()
        };

        let call_id = Uuid::new_v4().to_string();
        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending_calls
            .write()
            .await
            .insert(call_id.clone(), resp_tx);

        let frame = Frame::Invoke {
            call_id: call_id.clone(),
            tool: tool.to_string(),
            args,
        };

        if tx.send(frame).is_err() {
            self.pending_calls.write().await.remove(&call_id);
            return Err(anyhow!("Connection to device '{}' was lost", device_id));
        }

        match tokio::time::timeout(Duration::from_secs(timeout_secs), resp_rx).await {
            Ok(Ok(res)) => Ok(res),
            Ok(Err(_)) => Err(anyhow!("Device '{}' dropped tool response", device_id)),
            Err(_) => {
                self.pending_calls.write().await.remove(&call_id);
                Err(anyhow!(
                    "Tool '{}' on device '{}' timed out after {}s",
                    tool,
                    device_id,
                    timeout_secs
                ))
            }
        }
    }

    /// Completes a pending tool call when the Agent sends back an Output frame.
    pub async fn complete_call(&self, call_id: &str, ok: bool, data: Value) {
        if let Some(tx) = self.pending_calls.write().await.remove(call_id) {
            let _ = tx.send((ok, data));
        }
    }
}
