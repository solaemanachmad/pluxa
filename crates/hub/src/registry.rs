use anyhow::{anyhow, Result};
use proto::{DeviceInfo, Frame};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, RwLock};
use uuid::Uuid;

struct PendingCall {
    session: Uuid,
    tx: oneshot::Sender<(bool, Value)>,
}

struct ConnectedDevice {
    session: Uuid,
    owner_id: String,
    info: DeviceInfo,
    tx: mpsc::Sender<Frame>,
    shutdown: Option<oneshot::Sender<bool>>,
}

/// Manages all connected PC agents with strict per-user multi-tenant ownership isolation.
#[derive(Clone, Default)]
pub struct Registry {
    devices: Arc<RwLock<HashMap<String, ConnectedDevice>>>,
    pending_calls: Arc<RwLock<HashMap<String, PendingCall>>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub async fn register(
        &self,
        owner_id: String,
        info: DeviceInfo,
        tx: mpsc::Sender<Frame>,
    ) -> Result<Uuid> {
        self.register_connection(owner_id, info, tx, None).await
    }

    pub async fn register_connection(
        &self,
        owner_id: String,
        info: DeviceInfo,
        tx: mpsc::Sender<Frame>,
        shutdown: Option<oneshot::Sender<bool>>,
    ) -> Result<Uuid> {
        let id = info.device_id.clone();
        let mut devices = self.devices.write().await;
        if devices
            .get(&id)
            .is_some_and(|device| device.owner_id != owner_id)
        {
            return Err(anyhow!("Device identity belongs to another account"));
        }
        let session = Uuid::new_v4();
        if let Some(previous) = devices.insert(
            id,
            ConnectedDevice {
                session,
                owner_id,
                info,
                tx,
                shutdown,
            },
        ) {
            if let Some(signal) = previous.shutdown {
                let _ = signal.send(false);
            }
            self.pending_calls
                .write()
                .await
                .retain(|_, call| call.session != previous.session);
        }
        Ok(session)
    }

    pub async fn unregister_for(&self, device_id: &str, user_id: &str, is_admin: bool) -> bool {
        let mut devices = self.devices.write().await;
        if !devices.get(device_id).is_some_and(|device| {
            device.owner_id == user_id || (is_admin && device.owner_id == "system")
        }) {
            return false;
        }
        if let Some(device) = devices.remove(device_id) {
            if let Some(signal) = device.shutdown {
                let _ = signal.send(true);
            }
            self.pending_calls
                .write()
                .await
                .retain(|_, call| call.session != device.session);
        }
        true
    }

    pub async fn unregister_session(&self, device_id: &str, session: Uuid) {
        let mut devices = self.devices.write().await;
        if devices
            .get(device_id)
            .is_some_and(|device| device.session == session)
        {
            devices.remove(device_id);
        }
        drop(devices);
        self.pending_calls
            .write()
            .await
            .retain(|_, call| call.session != session);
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
        let (tx, resolved_tool, session) = {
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
            anyhow::ensure!(
                dev.info.mode.allows_tool(tool),
                "Tool is unavailable in this device's access mode"
            );
            // Map clean single-word tool names to legacy agent names if an older agent binary is connected
            if tool == "pty_session" {
                let expected = args.get("agent_instance").and_then(Value::as_str);
                anyhow::ensure!(
                    expected.is_some() && expected == dev.info.agent_instance.as_deref(),
                    "Terminal belongs to another agent process"
                );
            }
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
            (dev.tx.clone(), mapped, dev.session)
        };

        let call_id = Uuid::new_v4().to_string();
        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending_calls.write().await.insert(
            call_id.clone(),
            PendingCall {
                session,
                tx: resp_tx,
            },
        );

        let frame = Frame::Invoke {
            call_id: call_id.clone(),
            tool: resolved_tool,
            args,
        };

        if tx.try_send(frame).is_err() {
            self.pending_calls.write().await.remove(&call_id);
            return Err(anyhow!(
                "Device '{}' is disconnected or its queue is full",
                device_id
            ));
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

    pub async fn complete_call(&self, session: Uuid, call_id: &str, ok: bool, data: Value) {
        let mut pending = self.pending_calls.write().await;
        if pending
            .get(call_id)
            .is_some_and(|call| call.session == session)
        {
            if let Some(call) = pending.remove(call_id) {
                let _ = call.tx.send((ok, data));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto::AccessMode;

    fn device() -> DeviceInfo {
        DeviceInfo {
            device_id: "test-device".into(),
            agent_instance: None,
            name: "test".into(),
            os: "linux".into(),
            arch: "test".into(),
            hostname: "test".into(),
            mode: AccessMode::Readonly,
            workspace: "/test".into(),
            container: true,
            modules: vec![],
            tools: vec![],
        }
    }

    #[tokio::test]
    async fn supervised_connections_are_signalled_on_replacement_and_revocation() {
        let registry = Registry::new();
        let (first_stop, first_notice) = oneshot::channel();
        let (second_stop, second_notice) = oneshot::channel();
        let (tx, _rx) = mpsc::channel(1);
        registry
            .register_connection("owner".into(), device(), tx.clone(), Some(first_stop))
            .await
            .unwrap();
        registry
            .register_connection("owner".into(), device(), tx, Some(second_stop))
            .await
            .unwrap();
        assert!(!first_notice.await.unwrap());
        assert!(
            !registry
                .unregister_for("test-device", "outsider", false)
                .await
        );
        assert!(registry.unregister_for("test-device", "owner", false).await);
        assert!(second_notice.await.unwrap());
    }

    #[tokio::test]
    async fn stale_disconnect_preserves_new_session() {
        let registry = Registry::new();
        let (tx, _rx) = mpsc::channel(1);
        let old = registry
            .register("owner".into(), device(), tx.clone())
            .await
            .unwrap();
        let new = registry
            .register("owner".into(), device(), tx)
            .await
            .unwrap();
        registry.unregister_session("test-device", old).await;
        assert_eq!(registry.list_devices_for("owner", false).await.len(), 1);
        registry.unregister_session("test-device", new).await;
        assert!(registry.list_devices_for("owner", false).await.is_empty());
    }

    #[tokio::test]
    async fn different_owner_cannot_replace_device() {
        let registry = Registry::new();
        let (tx, _rx) = mpsc::channel(1);
        registry
            .register("owner".into(), device(), tx.clone())
            .await
            .unwrap();
        assert!(registry
            .register("other".into(), device(), tx)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn response_requires_matching_session() {
        let registry = Registry::new();
        let session = Uuid::new_v4();
        let (tx, mut rx) = oneshot::channel();
        registry
            .pending_calls
            .write()
            .await
            .insert("call".into(), PendingCall { session, tx });
        registry
            .complete_call(Uuid::new_v4(), "call", true, Value::Null)
            .await;
        assert!(matches!(
            rx.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        registry
            .complete_call(session, "call", true, Value::Null)
            .await;
        assert_eq!(rx.await.unwrap(), (true, Value::Null));
    }
}
