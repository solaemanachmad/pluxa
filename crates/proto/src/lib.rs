pub mod frame;
pub mod mcp;
pub mod policy;

pub use frame::{DeviceInfo, Frame};
pub use mcp::{JsonRpcError, JsonRpcRequest, JsonRpcResponse, ToolResult, ToolSpec};
pub use policy::AccessMode;
