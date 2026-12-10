mod ai_gateway;
mod artifacts;
mod auth;
mod config;
mod db;
mod ext;
mod github_conn;
mod host;
mod jobs;
mod kaggle;
mod mail;
mod mcp;
mod oauth;
mod portal;
mod provider;
mod pty;
mod registry;
mod relay;
mod research;
mod runs;
mod shield;
mod skills;
mod terminal;
mod totp;
mod trace;

use auth::PairStore;
use axum::{
    extract::DefaultBodyLimit,
    middleware,
    routing::{any, delete, get, patch, post},
    Router,
};
use config::Config;
use db::Db;
use registry::Registry;
use shield::RateLimit;
use tracing::info;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Db,
    pub pairs: PairStore,
    pub registry: Registry,
    pub kaggle: Option<kaggle::Service>,
    pub kaggle_limit: RateLimit,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let _otel = trace::init();

    let config = Config::from_env()?;
    let bind = config.bind_addr.clone();

    info!("Connecting to PostgreSQL database...");
    let db = Db::connect(&config.database_url).await?;
    info!("PostgreSQL connected and migrations verified.");

    if !config.research_token.is_empty() {
        let base = if !config.research_internal_url.is_empty() {
            config.research_internal_url.as_str()
        } else {
            config.research_url.trim_end_matches('/')
        };
        let endpoint = format!("{base}/mcp");
        let health = format!("{base}/health");
        if let Err(err) = db
            .ensure_managed_extension("research", "Research", &endpoint, &health, &config.research_token, false)
            .await
        {
            tracing::warn!(%err, "Failed to auto-register Research extension");
        } else {
            info!(%endpoint, "Research extension synchronized.");
        }
    }

    let kaggle = kaggle::Service::from_env()?;
    let state = AppState {
        config,
        db,
        pairs: PairStore::new(),
        registry: Registry::new(),
        kaggle,
        kaggle_limit: RateLimit::new(),
    };

    tokio::spawn(jobs::worker(state.clone()));
    tokio::spawn(runs::worker(state.clone()));
    tokio::spawn(kaggle::worker(state.clone()));
    tokio::spawn(artifacts::cleanup(state.clone()));

    let app = Router::new()
        // Portal SPA Routes & Zero-Config Bootstrap Endpoints
        .route("/", get(portal::index_page))
        .route("/login", get(portal::index_page))
        .route("/signup", get(portal::index_page))
        .route("/forgot", get(portal::index_page))
        .route("/console", get(portal::index_page))
        .route("/docs", get(portal::index_page))
        .route("/style.css", get(portal::style_css))
        .route("/app.js", get(portal::app_js))
        .route("/chunks/:name", get(portal::chunk_js))
        .route("/win", get(portal::install_ps1))
        .route("/sh", get(portal::install_sh))
        .route("/bin/agent.exe", get(portal::download_win_agent))
        .route("/bin/agent-linux", get(portal::download_linux_agent))
        .route("/bin/agent-macos-arm64", get(portal::download_macos_arm64_agent))
        .route("/bin/agent-macos-amd64", get(portal::download_macos_amd64_agent))
        .route("/install.ps1", get(portal::install_ps1))
        .route("/install.sh", get(portal::install_sh))
        // Email Auth, Account, 2FA, Pairing & Control Plane API
        .route("/api/status", get(portal::status_api))
        .route("/api/auth/register", post(portal::register_user))
        .route("/api/auth/verify", post(portal::verify_email))
        .route("/api/auth/login", post(portal::login_user))
        .route("/api/auth/forgot", post(portal::forgot_password))
        .route("/api/auth/reset", post(portal::reset_password))
        .route("/api/auth/logout", post(portal::logout_user))
        .route("/api/account/profile", post(portal::update_profile))
        .route("/api/account/password", post(portal::change_password))
        .route("/api/account/totp/setup", post(portal::totp_setup))
        .route("/api/account/totp/verify", post(portal::totp_verify))
        .route("/api/account/totp/disable", post(portal::totp_disable))
        .route("/api/account/sessions", get(portal::list_sessions))
        .route("/api/account/sessions/revoke", post(portal::revoke_session))
        .route("/api/pair/request", post(portal::request_pair))
        .route("/api/pair/poll/:code", get(portal::poll_pair))
        .route("/api/pair/preview", post(portal::preview_pair))
        .route("/api/pair/approve", post(portal::approve_pair))
        .route("/api/qr", get(portal::qr_code_api))
        .route("/api/devices/rename", post(portal::rename_device))
        .route("/api/devices/revoke", post(portal::revoke_device))
        .route(
            "/api/extensions",
            get(portal::list_extensions).post(portal::create_extension),
        )
        .route("/api/extensions/toggle", post(portal::toggle_extension))
        .route(
            "/api/extensions/token",
            post(portal::update_extension_token),
        )
        .route("/api/extensions/delete", post(portal::delete_extension))
        .route("/api/server/health", get(host::health))
        .route("/api/research/status", get(research::status))
        .route("/api/research/remind", post(research::remind))
        .route(
            "/api/research/*path",
            any(research::proxy).layer(DefaultBodyLimit::max(55 * 1024 * 1024)),
        )
        .route("/api/skills", get(skills::list).post(skills::create))
        .route(
            "/api/skills/:slug",
            patch(skills::update).delete(skills::remove),
        )
        .route("/api/audit", get(portal::audit_logs))
        .route(
            "/api/artifacts",
            get(artifacts::list).post(artifacts::create),
        )
        .route("/api/artifacts/transfer", post(artifacts::transfer))
        .route("/api/artifacts/:id", delete(artifacts::remove))
        .route("/api/artifacts/:id/retention", post(artifacts::retention))
        .route(
            "/api/artifacts/:id/chunks/:offset",
            get(artifacts::download).put(artifacts::append),
        )
        .route("/api/artifacts/:id/finalize", post(artifacts::finish))
        .route(
            "/api/pty/:device/sessions",
            get(pty::list).post(pty::create),
        )
        .route("/api/pty/:device/sessions/:id", post(pty::control))
        .route("/api/kaggle/connections", get(kaggle::list).post(kaggle::create))
        .route("/api/kaggle/connections/:id", delete(kaggle::disconnect).patch(kaggle::update))
        .route("/api/kaggle/connections/:id/check", post(kaggle::check))
        .route("/api/kaggle/connections/:id/verify", post(kaggle::verify))
        .route("/api/kaggle/connections/:id/preferences", patch(kaggle::update_preferences))
        .route("/api/kaggle/connections/:id/notebooks", get(kaggle::notebooks))
        .route("/api/kaggle/connections/:id/notebooks/detail", get(kaggle::notebook_detail))
        .route("/api/kaggle/connections/:id/notebooks/status", get(kaggle::notebook_status))
        .route("/api/kaggle/connections/:id/notebooks/save", post(kaggle::save_notebook_direct))
        .route("/api/kaggle/connections/:id/datasets", get(kaggle::datasets))
        .route("/api/kaggle/connections/:id/datasets/detail", get(kaggle::dataset_detail))
        .route("/api/kaggle/approvals", post(kaggle::create_approval))
        .route("/api/kaggle/runs", post(kaggle::submit_run))
        .route("/api/kaggle/runs/batch", post(kaggle::submit_batch))
        .route(
            "/api/github/connections",
            get(github_conn::list).post(github_conn::create),
        )
        .route(
            "/api/github/connections/:id",
            patch(github_conn::update).delete(github_conn::disconnect),
        )
        .route(
            "/api/github/connections/:id/repos",
            get(github_conn::repos),
        )
        .route(
            "/api/github/connections/:id/ref",
            get(github_conn::resolve_repo_ref),
        )
        .route(
            "/api/github/connections/:id/branches",
            get(github_conn::branches),
        )
        .route(
            "/api/github/connections/:id/notebooks",
            get(github_conn::notebooks),
        )
        .route(
            "/api/ai/connections",
            get(ai_gateway::list).post(ai_gateway::create),
        )
        .route(
            "/api/ai/connections/:id",
            patch(ai_gateway::update).delete(ai_gateway::disconnect),
        )
        .route(
            "/api/ai/connections/:id/test",
            post(ai_gateway::test_connection),
        )
        .route("/api/ai/v1/models", get(ai_gateway::v1_models))
        .route(
            "/api/ai/v1/chat/completions",
            post(ai_gateway::v1_chat_completions),
        )
        .route("/api/ai/v1/embeddings", post(ai_gateway::v1_embeddings))
        .route("/api/jobs", get(jobs::list).post(jobs::submit))
        .route("/api/jobs/:id/cancel", post(jobs::cancel))
        .route("/api/runs", get(runs::list).post(runs::submit))
        .route("/api/runs/providers", get(runs::providers))
        .route("/api/runs/:id", get(runs::detail))
        .route("/api/runs/:id/artifacts", get(runs::artifacts))
        .route("/api/runs/:id/import", post(runs::import))
        .route("/api/runs/:id/cancel", post(runs::cancel))
        .route("/api/runs/:id/wandb", post(kaggle::link_wandb))
        .route(
            "/api/terminal/:device/jobs",
            get(terminal::history).post(terminal::execute),
        )
        // MCP OAuth 2.0 + PKCE + Dynamic Client Registration (ChatGPT & Claude.ai Web)
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(oauth::protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::auth_server_metadata),
        )
        .route("/oauth/register", post(oauth::register_client))
        .route(
            "/oauth/authorize",
            get(oauth::authorize_get).post(oauth::authorize_post),
        )
        .route("/oauth/token", post(oauth::token_exchange))
        // Outbound WebSocket Tunnel for PC Agents
        .route("/ws/agent", get(relay::agent_ws))
        // Universal MCP Endpoint
        .route("/mcp", post(mcp::mcp_handler))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(
            RateLimit::new(),
            shield::throttle,
        ))
        .layer(middleware::from_fn(shield::headers))
        .layer(trace::http_layer())
        .with_state(state);

    info!("Pluxa Hub v0.2.0 listening on http://{}", bind);
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}
