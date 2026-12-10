mod cli;
mod guard;
mod modules;
mod pair;
mod tunnel;

use clap::Parser;
use cli::Cli;
use guard::Guard;
use modules::ModuleHost;
use proto::DeviceInfo;
use std::sync::Arc;
use tracing::info;

fn detect_hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown-pc".to_string())
}

fn is_running_in_container() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || std::env::var("CONTAINER").is_ok()
        || std::env::var("KUBERNETES_SERVICE_HOST").is_ok()
}

#[cfg(windows)]
fn enable_windows_dpi_awareness() {
    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDPIAware() -> i32;
    }
    unsafe {
        let _ = SetProcessDPIAware();
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        enable_windows_dpi_awareness();
        let arguments: Vec<_> = std::env::args_os().collect();
        if arguments
            .get(1)
            .is_some_and(|value| value == "--pluxa-pty-helper")
        {
            anyhow::ensure!(arguments.len() == 3, "Invalid PTY helper arguments");
            let id = arguments[2]
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid PTY helper ID"))?;
            std::process::exit(modules::pty_windows::helper(id)?);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let arguments: Vec<_> = std::env::args_os().collect();
        if arguments
            .get(1)
            .is_some_and(|value| value == "--pluxa-pty-monitor")
        {
            anyhow::ensure!(arguments.len() == 4, "Invalid PTY monitor arguments");
            let pid = arguments[2]
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid PTY parent ID"))?
                .parse()?;
            let start = arguments[3]
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid PTY parent timestamp"))?
                .parse()?;
            std::process::exit(modules::pty_linux::monitor_helper(pid, start)?);
        }
    }
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "agent=info".to_string()))
        .init();

    let args = Cli::parse();
    let hostname = detect_hostname();
    let device_id = args.name.unwrap_or_else(|| hostname.to_lowercase());
    anyhow::ensure!(
        !device_id.is_empty()
            && device_id.len() <= 128
            && device_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && !device_id.ends_with('.'),
        "Device ID must use letters, numbers, hyphens, underscores, or internal dots"
    );
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();

    let guard = Guard::new(args.mode, args.workspace)?;
    let host = Arc::new(ModuleHost::default_modules());

    info!(
        "Starting Pluxa Agent '{}' (OS: {}/{}, Mode: {}, Workspace: {})",
        device_id,
        os,
        arch,
        guard.mode.as_str(),
        guard.workspace.display()
    );

    let info = DeviceInfo {
        agent_instance: Some(uuid::Uuid::new_v4().to_string()),
        name: device_id.clone(),
        device_id: device_id.clone(),
        os: os.clone(),
        arch,
        hostname,
        mode: guard.mode,
        workspace: guard.workspace.display().to_string(),
        container: is_running_in_container(),
        modules: host.module_names(),
        tools: host
            .all_tools()
            .into_iter()
            .filter(|tool| guard.mode.allows_tool(&tool.name))
            .collect(),
    };

    let mut explicit_token = args.token.clone();
    loop {
        let token = pair::acquire_token(
            &args.hub,
            &device_id,
            &os,
            guard.mode,
            explicit_token.take(),
            args.ephemeral,
        )
        .await?;

        match tunnel::run_until_rejected(
            args.hub.clone(),
            token,
            info.clone(),
            guard.clone(),
            host.clone(),
        )
        .await
        {
            tunnel::TunnelExit::AuthRejected => {
                tracing::warn!("Clearing rejected device token and starting fresh pairing...");
                pair::clear_saved_token(&device_id);
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            tunnel::TunnelExit::Disconnected | tunnel::TunnelExit::Replaced => break,
        }
    }
    Ok(())
}
