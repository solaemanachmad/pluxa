use anyhow::{anyhow, Result};
use proto::{DeviceInfo, Frame};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, RwLock};
use uuid::Uuid;

struct ConnectedDevice {
    owner_id: String,
    info: DeviceInfo,
    tx: mpsc::UnboundedSender<Frame>,
}

/// Manages all connected PC agents with strict per-user multi-tenant ownership isolation.
#[derive(Clone, Default)]
pub struct Registry {
    devices: Arc<RwLock<HashMap<String, ConnectedDevice>>>,
    pending_calls: Arc<RwLock<HashMap<String, oneshot::Sender<(bool, Value)>>>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn register(
        &self,
        owner_id: String,
        info: DeviceInfo,
        tx: mpsc::UnboundedSender<Frame>,
    ) {
        let id = info.device_id.clone();
        self.devices
            .write()
            .await
            .insert(id, ConnectedDevice { owner_id, info, tx });
    }

    pub async fn unregister(&self, device_id: &str) {
        self.devices.write().await.remove(device_id);
    }

    /// Lists only devices owned by `user_id` (admins also see system sandbox devices).
    pub async fn list_devices_for(&self, user_id: &str, is_admin: bool) -> Vec<DeviceInfo> {
        self.devices
            .read()
            .await
            .values()
            .filter(|d| d.owner_id == user_id || (is_admin && d.owner_id == "system"))
            .map(|d| d.info.clone())
            .collect()
    }

    pub async fn rename(
        &self,
        user_id: &str,
        is_admin: bool,
        device_id: &str,
        new_name: &str,
    ) -> bool {
        let mut devices = self.devices.write().await;
        if let Some(dev) = devices.get_mut(device_id) {
            if dev.owner_id == user_id || (is_admin && dev.owner_id == "system") {
                dev.info.name = new_name.to_string();
                return true;
            }
        }
        false
    }

    /// Dispatches a tool call to a specific PC agent after verifying ownership isolation.
    pub async fn invoke_on_device(
        &self,
        user_id: &str,
        is_admin: bool,
        device_id: &str,
        tool: &str,
        args: Value,
        timeout_secs: u64,
    ) -> Result<(bool, Value)> {
        let (tx, resolved_tool) = {
            let devices = self.devices.read().await;
            let dev = devices
                .get(device_id)
                .or_else(|| {
                    devices.values().find(|d| {
                        (d.owner_id == user_id || (is_admin && d.owner_id == "system"))
                            && d.info.name.eq_ignore_ascii_case(device_id)
                    })
                })
                .ok_or_else(|| {
                    anyhow!(
                        "Device '{}' is not currently connected. Call 'devices' to check online machines.",
                        device_id
                    )
                })?;
            let allowed = dev.owner_id == user_id || (is_admin && dev.owner_id == "system");
            if !allowed {
                return Err(anyhow!(
                    "Access denied: Device '{}' belongs to another account.",
                    device_id
                ));
            }
            // Map clean single-word tool names to legacy agent names if an older agent binary is connected
            let has_exact = dev.info.tools.iter().any(|t| t.name == tool);
            let mapped = if has_exact {
                tool.to_string()
            } else {
                match tool {
                    "files" => "fs_list",
                    "read" => "fs_read",
                    "write" => "fs_write",
                    "run" => "shell_exec",
                    "info" => "sys_info",
                    other => other,
                }
                .to_string()
            };
            (dev.tx.clone(), mapped)
        };

        let call_id = Uuid::new_v4().to_string();
        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending_calls
            .write()
            .await
            .insert(call_id.clone(), resp_tx);

        let frame = Frame::Invoke {
            call_id: call_id.clone(),
            tool: resolved_tool,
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

    pub async fn complete_call(&self, call_id: &str, ok: bool, data: Value) {
        if let Some(tx) = self.pending_calls.write().await.remove(call_id) {
            let _ = tx.send((ok, data));
        }
    }
}
