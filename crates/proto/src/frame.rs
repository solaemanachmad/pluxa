use crate::mcp::ToolSpec;
use crate::policy::AccessMode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CLIPBOARD_OPT_IN_MODULE: &str = "clipboard-opt-in-v1";

/// Information about a paired/connected PC agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_instance: Option<String>,
    #[serde(default)]
    pub name: String,
    pub os: String,
    pub arch: String,
    pub hostname: String,
    pub mode: AccessMode,
    pub workspace: String,
    pub container: bool,
    pub modules: Vec<String>,
    pub tools: Vec<ToolSpec>,
}

impl DeviceInfo {
    pub fn allows_tool(&self, tool: &str) -> bool {
        self.mode.allows_tool(tool)
            && (tool != "clip"
                || self.modules.iter().any(|name| name == CLIPBOARD_OPT_IN_MODULE)
                    && self.tools.iter().any(|spec| spec.name == tool))
    }
}

/// Wire protocol frames exchanged over WebSocket between Hub (Oracle Cloud) and Agent (PC).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Frame {
    /// Sent by Agent upon WebSocket connection to register itself.
    Register {
        token: String,
        info: DeviceInfo,
    },
    /// Sent by Hub confirming registration.
    Registered {
        ok: bool,
        message: String,
    },
    /// Sent by Hub to execute a tool on a specific PC Agent.
    Invoke {
        call_id: String,
        tool: String,
        args: Value,
    },
    /// Sent by Agent returning the output of a tool invocation.
    Output {
        call_id: String,
        ok: bool,
        data: Value,
    },
    /// End supervised sessions because this authenticated connection was replaced or revoked.
    AgentStop {
        revoked: bool,
    },
    /// Sent by Agent after stopping supervised sessions in response to `AgentStop`.
    AgentStopAck {
        revoked: bool,
    },
    /// Heartbeat ping/pong.
    Ping,
    Pong,
}

#[cfg(test)]
mod tests {
    use super::Frame;

    #[test]
    fn agent_stop_and_ack_roundtrip() {
        for revoked in [true, false] {
            let stop = Frame::AgentStop { revoked };
            let encoded = serde_json::to_string(&stop).unwrap();
            let decoded: Frame = serde_json::from_str(&encoded).unwrap();
            assert!(matches!(decoded, Frame::AgentStop { revoked: r } if r == revoked));

            let ack = Frame::AgentStopAck { revoked };
            let encoded = serde_json::to_string(&ack).unwrap();
            let decoded: Frame = serde_json::from_str(&encoded).unwrap();
            assert!(matches!(decoded, Frame::AgentStopAck { revoked: r } if r == revoked));
        }
    }
}
