use crate::auth;
use crate::ext;
use crate::AppState;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CpuTimes {
    idle: u64,
    total: u64,
}

fn parse_proc_stat_cpu(raw: &str) -> Option<CpuTimes> {
    let first = raw.lines().find(|l| l.starts_with("cpu "))?;
    let nums: Vec<u64> = first
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if nums.len() < 4 {
        return None;
    }
    let idle = nums[3].saturating_add(*nums.get(4).unwrap_or(&0));
    let total: u64 = nums.iter().copied().sum();
    Some(CpuTimes { idle, total })
}

fn cpu_percent_delta(a: CpuTimes, b: CpuTimes) -> f64 {
    let d_total = b.total.saturating_sub(a.total);
    let d_idle = b.idle.saturating_sub(a.idle);
    if d_total == 0 {
        return 0.0;
    }
    let busy = d_total.saturating_sub(d_idle) as f64;
    ((busy / d_total as f64) * 100.0).clamp(0.0, 100.0)
}

#[derive(Debug, Clone, PartialEq)]
struct MemStats {
    total_bytes: u64,
    used_bytes: u64,
    available_bytes: u64,
    used_percent: f64,
    swap_total_bytes: u64,
    swap_used_bytes: u64,
}

fn parse_meminfo(raw: &str) -> Option<MemStats> {
    let mut mem_total_kb = 0u64;
    let mut mem_avail_kb = None;
    let mut mem_free_kb = 0u64;
    let mut buffers_kb = 0u64;
    let mut cached_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    for line in raw.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let val = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        match key.trim() {
            "MemTotal" => mem_total_kb = val,
            "MemAvailable" => mem_avail_kb = Some(val),
            "MemFree" => mem_free_kb = val,
            "Buffers" => buffers_kb = val,
            "Cached" => cached_kb = val,
            "SwapTotal" => swap_total_kb = val,
            "SwapFree" => swap_free_kb = val,
            _ => {}
        }
    }

    if mem_total_kb == 0 {
        return None;
    }
    let avail_kb = mem_avail_kb.unwrap_or_else(|| mem_free_kb + buffers_kb + cached_kb);
    let used_kb = mem_total_kb.saturating_sub(avail_kb);
    let total_bytes = mem_total_kb.saturating_mul(1024);
    let available_bytes = avail_kb.saturating_mul(1024);
    let used_bytes = used_kb.saturating_mul(1024);
    let used_percent = ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0);
    let swap_total_bytes = swap_total_kb.saturating_mul(1024);
    let swap_used_bytes = swap_total_kb.saturating_sub(swap_free_kb).saturating_mul(1024);

    Some(MemStats {
        total_bytes,
        used_bytes,
        available_bytes,
        used_percent,
        swap_total_bytes,
        swap_used_bytes,
    })
}

fn parse_loadavg(raw: &str) -> [f64; 3] {
    let mut parts = raw.split_whitespace();
    let l1 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let l5 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    let l15 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
    [l1, l5, l15]
}

fn parse_uptime_secs(raw: &str) -> u64 {
    raw.split_whitespace()
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .map(|v| v.max(0.0) as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq)]
struct DiskStats {
    mount: String,
    total_bytes: u64,
    used_bytes: u64,
    available_bytes: u64,
    used_percent: f64,
}

fn parse_df_posix(raw: &str) -> Option<DiskStats> {
    let line = raw.lines().skip(1).find(|l| !l.trim().is_empty())?;
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 6 {
        return None;
    }
    let total_bytes = cols[1].parse::<u64>().ok()?;
    let used_bytes = cols[2].parse::<u64>().ok()?;
    let available_bytes = cols[3].parse::<u64>().ok()?;
    let mount = cols[5..].join(" ");
    let used_percent = if total_bytes > 0 {
        ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    Some(DiskStats {
        mount,
        total_bytes,
        used_bytes,
        available_bytes,
        used_percent,
    })
}

fn parse_cpu_info(raw: &str) -> (usize, String) {
    let mut cores = 0usize;
    let mut model = String::new();
    for line in raw.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if key == "processor" {
            cores += 1;
        } else if model.is_empty() && matches!(key, "model name" | "Model" | "Hardware") && !val.is_empty() {
            model = val.to_string();
        }
    }
    if cores == 0 {
        cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
    }
    if model.is_empty() {
        model = format!("{} CPU", std::env::consts::ARCH);
    }
    (cores, model)
}

fn read_os_pretty_name() -> String {
    if let Ok(raw) = std::fs::read_to_string("/etc/os-release") {
        for line in raw.lines() {
            if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                return val.trim().trim_matches('"').to_string();
            }
        }
    }
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn read_hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "pluxa-server".to_string())
}

async fn sample_cpu_percent() -> f64 {
    let Ok(first) = tokio::fs::read_to_string("/proc/stat").await else {
        return 0.0;
    };
    let Some(t1) = parse_proc_stat_cpu(&first) else {
        return 0.0;
    };
    tokio::time::sleep(Duration::from_millis(120)).await;
    let Ok(second) = tokio::fs::read_to_string("/proc/stat").await else {
        return 0.0;
    };
    let Some(t2) = parse_proc_stat_cpu(&second) else {
        return 0.0;
    };
    cpu_percent_delta(t1, t2)
}

async fn sample_disk_root() -> Option<DiskStats> {
    let out = Command::new("df")
        .args(["-B1", "-P", "/"])
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_df_posix(&text)
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Returns live host server health metrics (CPU, RAM, Disk, Uptime, Services) for admins (`GET /api/server/health`).
pub async fn health(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(principal) =
        auth::resolve_principal(&headers, &state.db, &state.config.master_token).await
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Unauthorized" })),
        );
    };
    if !principal.is_admin() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "ok": false, "error": "Admin access required." })),
        );
    }

    let db_t0 = Instant::now();
    let db_ok = state.db.ping().await.is_ok();
    let db_latency_ms = db_t0.elapsed().as_millis() as u64;

    let (cpu_pct, disk) = tokio::join!(sample_cpu_percent(), sample_disk_root());

    let mem = tokio::fs::read_to_string("/proc/meminfo")
        .await
        .ok()
        .and_then(|raw| parse_meminfo(&raw));
    let loadavg = tokio::fs::read_to_string("/proc/loadavg")
        .await
        .ok()
        .map(|raw| parse_loadavg(&raw))
        .unwrap_or([0.0, 0.0, 0.0]);
    let uptime_secs = tokio::fs::read_to_string("/proc/uptime")
        .await
        .ok()
        .map(|raw| parse_uptime_secs(&raw))
        .unwrap_or(0);
    let (cpu_cores, cpu_model) = tokio::fs::read_to_string("/proc/cpuinfo")
        .await
        .ok()
        .map(|raw| parse_cpu_info(&raw))
        .unwrap_or_else(|| (1, format!("{} CPU", std::env::consts::ARCH)));

    let online_devices = state
        .registry
        .list_devices_for(&principal.user_id, true)
        .await;
    let paired_devices = state
        .db
        .list_paired_devices(&principal.user_id, false)
        .await
        .unwrap_or_default();

    let mut services: Vec<Value> = vec![
        json!({ "name": "Pluxa Hub", "status": "online", "detail": format!("v{}", env!("CARGO_PKG_VERSION")) }),
        json!({
            "name": "PostgreSQL",
            "status": if db_ok { "online" } else { "offline" },
            "detail": if db_ok { format!("{db_latency_ms} ms") } else { "unreachable".to_string() }
        }),
    ];

    if let Some(res_ext) = state.db.get_extension_by_slug("research").await {
        if res_ext.enabled {
            let t0 = Instant::now();
            let ok = ext::check_health(&res_ext).await;
            let ms = t0.elapsed().as_millis() as u64;
            services.push(json!({
                "name": "Pluxa Research",
                "status": if ok { "online" } else { "offline" },
                "detail": if ok { format!("{ms} ms") } else { "unreachable".to_string() }
            }));
        }
    }

    services.push(json!({
        "name": "Connected Agents",
        "status": if online_devices.is_empty() { "idle" } else { "online" },
        "detail": format!("{} online / {} paired", online_devices.len(), paired_devices.len())
    }));

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "host": {
                "name": "Oracle Server",
                "hostname": read_hostname(),
                "os": read_os_pretty_name(),
                "arch": std::env::consts::ARCH,
                "uptime_secs": uptime_secs,
            },
            "cpu": {
                "used_percent": round1(cpu_pct),
                "cores": cpu_cores,
                "model": cpu_model,
                "load_1m": round1(loadavg[0]),
                "load_5m": round1(loadavg[1]),
                "load_15m": round1(loadavg[2]),
            },
            "memory": mem.map(|m| json!({
                "total_bytes": m.total_bytes,
                "used_bytes": m.used_bytes,
                "available_bytes": m.available_bytes,
                "used_percent": round1(m.used_percent),
                "swap_total_bytes": m.swap_total_bytes,
                "swap_used_bytes": m.swap_used_bytes,
            })),
            "disk": disk.map(|d| json!({
                "mount": d.mount,
                "total_bytes": d.total_bytes,
                "used_bytes": d.used_bytes,
                "available_bytes": d.available_bytes,
                "used_percent": round1(d.used_percent),
            })),
            "services": services,
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_cpu_delta_and_parses_proc_files() {
        let s1 = "cpu  100 0 50 850 0 0 0 0\ncpu0 50 0 25 425\n";
        let s2 = "cpu  150 0 75 875 0 0 0 0\ncpu0 75 0 38 437\n";
        let t1 = parse_proc_stat_cpu(s1).unwrap();
        let t2 = parse_proc_stat_cpu(s2).unwrap();
        assert!((cpu_percent_delta(t1, t2) - 75.0).abs() < 0.01);

        let mem = parse_meminfo(
            "MemTotal:       16384000 kB\nMemFree:         2000000 kB\nMemAvailable:    8192000 kB\nSwapTotal:       2048000 kB\nSwapFree:        1024000 kB\n",
        )
        .unwrap();
        assert!((mem.used_percent - 50.0).abs() < 0.01);
        assert_eq!(mem.swap_used_bytes, 1024000 * 1024);

        let load = parse_loadavg("0.42 0.35 0.28 1/240 1234\n");
        assert!((load[0] - 0.42).abs() < 0.001);
        assert_eq!(parse_uptime_secs("93784.55 123456.11\n"), 93784);

        let df = "Filesystem     1-blocks        Used   Available Capacity Mounted on\n/dev/sda1   50000000000 15000000000 35000000000      30% /\n";
        let disk = parse_df_posix(df).unwrap();
        assert_eq!(disk.mount, "/");
        assert!((disk.used_percent - 30.0).abs() < 0.01);
    }
}
