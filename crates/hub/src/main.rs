mod auth;
mod config;
mod mcp;
mod portal;
mod registry;
mod relay;

use auth::AuthStore;
use axum::{
    routing::{get, post},
    Router,
};
use config::Config;
use registry::Registry;
use tracing::info;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub auth: AuthStore,
    pub registry: Registry,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "hub=info,axum=info".to_string()),
        )
        .init();

    let config = Config::from_env();
    let bind = config.bind_addr.clone();

    let state = AppState {
        config,
        auth: AuthStore::new(),
        registry: Registry::new(),
    };

    let app = Router::new()
        // Portal UI & Clean Bootstrap Endpoints (no ugly extensions needed!)
        .route("/", get(portal::index_page))
        .route("/style.css", get(portal::style_css))
        .route("/app.js", get(portal::app_js))
        .route("/win", get(portal::install_ps1))
        .route("/sh", get(portal::install_sh))
        .route("/bin/agent.exe", get(portal::download_win_agent))
        .route("/bin/agent-linux", get(portal::download_linux_agent))
        .route("/install.ps1", get(portal::install_ps1))
        .route("/install.sh", get(portal::install_sh))
        // API & Device Pairing
        .route("/api/status", get(portal::status_api))
        .route("/api/pair/request", post(portal::request_pair))
        .route("/api/pair/poll/:code", get(portal::poll_pair))
        .route("/api/pair/approve", post(portal::approve_pair))
        // Outbound WebSocket Tunnel for PC Agents
        .route("/ws/agent", get(relay::agent_ws))
        // Universal MCP Endpoint (Claude, ChatGPT, WorkBuddy, Cursor, Gemini, Qwen)
        .route("/mcp", post(mcp::mcp_handler))
        .with_state(state);

    info!("Pluxa Hub listening on http://{}", bind);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    axum::serve(listener, app).await?;
    Ok(())
}
