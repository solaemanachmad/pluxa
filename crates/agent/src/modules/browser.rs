use crate::guard::Guard;
use crate::modules::Module;
use anyhow::{anyhow, ensure, Result};
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use proto::ToolSpec;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio_tungstenite::tungstenite::Message;

const DEFAULT_CDP_PORT: u16 = 9222;
const MAX_BATCH_DOWNLOADS: usize = 30;
const MAX_DOWNLOAD_BYTES: u64 = 250 * 1024 * 1024;

pub struct BrowserModule;

#[async_trait]
impl Module for BrowserModule {
    fn name(&self) -> &'static str {
        "browser"
    }

    fn tools(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "browser".into(),
            description: "Control the user's local Microsoft Edge or Google Chrome via Chrome DevTools Protocol (CDP, requires full mode). Shares live local logins/VPN, reads the entire DOM/tables/PDF links (including below the fold), clicks/fills elements, and batch-downloads authenticated files using the browser's live session cookies.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "device": { "type": "string", "description": "Target machine name or ID" },
                    "action": {
                        "type": "string",
                        "enum": ["status", "launch", "tabs", "navigate", "snapshot", "click", "fill", "eval", "download"],
                        "description": "Browser CDP action: 'status' (check CDP), 'launch' (open Edge/Chrome with persistent profile & CDP), 'tabs' (list open tabs), 'navigate' (go to URL), 'snapshot' (extract full DOM text, tables, links, pdf_links, controls), 'click' (click selector or text), 'fill' (type into input selector), 'eval' (run JS), 'download' (batch-download authenticated URLs using live browser cookies)"
                    },
                    "port": { "type": "integer", "minimum": 1024, "maximum": 65535, "description": "Local CDP port (default 9222)" },
                    "engine": { "type": "string", "enum": ["edge", "chrome"], "description": "Browser engine for 'launch' (default: edge on Windows, chrome otherwise)" },
                    "target_id": { "type": "string", "description": "Optional tab target_id from 'tabs'" },
                    "tab_match": { "type": "string", "description": "Optional URL/title substring to pick a matching tab automatically" },
                    "url": { "type": "string", "description": "URL for 'launch', 'navigate', or single-file 'download'" },
                    "urls": { "type": "array", "items": { "type": "string" }, "description": "List of URLs (up to 30) for batch 'download' using live browser cookies" },
                    "new_tab": { "type": "boolean", "description": "Open a new tab for 'navigate' (default false)" },
                    "selector": { "type": "string", "description": "CSS selector for 'click', 'fill', or scoped 'snapshot'" },
                    "text": { "type": "string", "description": "Visible text match for 'click', or value to enter for 'fill'" },
                    "submit": { "type": "boolean", "description": "Submit enclosing form after 'fill'" },
                    "script": { "type": "string", "description": "JavaScript expression to evaluate for 'eval'" },
                    "dir": { "type": "string", "description": "Destination folder (relative to workspace or absolute) for 'download' (default: downloads)" },
                    "path": { "type": "string", "description": "Destination file path for single-file 'download'" },
                    "overwrite": { "type": "boolean", "description": "Allow replacing an existing file at the destination path (default: false; fail or pick unique name instead of clobbering)" }
                },
                "required": ["action"]
            }),
            annotations: None,
        }]
    }

    async fn execute(&self, tool: &str, args: Value, guard: &Guard) -> Result<Value> {
        ensure!(tool == "browser", "Unsupported browser tool: {}", tool);
        guard.ensure_full_allowed()?;

        let action = args
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("status");
        let port = args
            .get("port")
            .and_then(Value::as_u64)
            .map(|p| p.clamp(1024, 65535) as u16)
            .unwrap_or(DEFAULT_CDP_PORT);

        match action {
            "status" => cdp_status(port).await,
            "launch" => cdp_launch(port, &args).await,
            "tabs" => {
                let tabs = fetch_page_tabs(port).await?;
                Ok(json!({ "ok": true, "port": port, "count": tabs.len(), "tabs": tabs }))
            }
            "navigate" => cdp_navigate(port, &args).await,
            "snapshot" => cdp_snapshot(port, &args).await,
            "click" => cdp_click(port, &args).await,
            "fill" => cdp_fill(port, &args).await,
            "eval" => cdp_eval(port, &args).await,
            "download" => cdp_download(port, &args, guard).await,
            other => Err(anyhow!("Unsupported browser action '{}'", other)),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct CdpTarget {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(rename = "type", default)]
    target_type: String,
    #[serde(rename = "webSocketDebuggerUrl", default)]
    ws_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct CdpCookie {
    name: String,
    value: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    secure: bool,
}

fn cdp_http_client(timeout_secs: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .no_proxy()
        .build()?)
}

async fn fetch_cdp_targets(port: u16) -> Result<Vec<CdpTarget>> {
    let client = cdp_http_client(4)?;
    let url = format!("http://127.0.0.1:{}/json/list", port);
    let resp = client.get(&url).send().await.map_err(|e| {
        anyhow!(
            "Local browser CDP is not reachable on 127.0.0.1:{} ({}). Call browser(action='launch') to open Edge/Chrome with persistent login and remote debugging enabled.",
            port,
            e
        )
    })?;
    ensure!(
        resp.status().is_success(),
        "CDP /json/list returned HTTP {}",
        resp.status()
    );
    let targets: Vec<CdpTarget> = resp.json().await?;
    Ok(targets)
}

async fn fetch_page_tabs(port: u16) -> Result<Vec<Value>> {
    let targets = fetch_cdp_targets(port).await?;
    let tabs = targets
        .into_iter()
        .filter(|t| t.target_type == "page" && !t.ws_url.is_empty())
        .map(|t| {
            json!({
                "target_id": t.id,
                "title": t.title,
                "url": t.url
            })
        })
        .collect();
    Ok(tabs)
}

fn pick_tab<'a>(
    targets: &'a [CdpTarget],
    target_id: Option<&str>,
    tab_match: Option<&str>,
) -> Result<&'a CdpTarget> {
    let pages: Vec<&CdpTarget> = targets
        .iter()
        .filter(|t| t.target_type == "page" && !t.ws_url.is_empty())
        .collect();
    ensure!(
        !pages.is_empty(),
        "No open browser page tabs found on CDP port. Open a tab or call browser(action='navigate', new_tab=true, url='...')."
    );

    if let Some(id) = target_id.map(str::trim).filter(|s| !s.is_empty()) {
        return pages
            .into_iter()
            .find(|t| t.id == id)
            .ok_or_else(|| anyhow!("Browser tab '{}' not found", id));
    }

    if let Some(needle) = tab_match
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase())
    {
        if let Some(found) = pages.iter().find(|t| {
            t.url.to_ascii_lowercase().contains(&needle)
                || t.title.to_ascii_lowercase().contains(&needle)
        }) {
            return Ok(*found);
        }
    }

    // Prefer a real web page over internal devtools/newtab pages.
    if let Some(web) = pages.iter().find(|t| {
        (t.url.starts_with("http://") || t.url.starts_with("https://"))
            && !t.url.starts_with("devtools://")
    }) {
        return Ok(*web);
    }

    Ok(pages[0])
}

async fn cdp_status(port: u16) -> Result<Value> {
    let client = cdp_http_client(3)?;
    let ver_url = format!("http://127.0.0.1:{}/json/version", port);
    match client.get(&ver_url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let version: Value = resp.json().await.unwrap_or_else(|_| json!({}));
            let tabs = fetch_page_tabs(port).await.unwrap_or_default();
            Ok(json!({
                "ok": true,
                "connected": true,
                "port": port,
                "browser": version.get("Browser").and_then(Value::as_str).unwrap_or("Chromium"),
                "tab_count": tabs.len(),
                "tabs": tabs
            }))
        }
        _ => Ok(json!({
            "ok": true,
            "connected": false,
            "port": port,
            "hint": "No local Edge/Chrome debugging session detected on this port. Call browser(action='launch', engine='edge', url='...') to start a visible local browser window with persistent logins and full DOM/download support."
        })),
    }
}

fn pluxa_browser_profile_dir(engine: &str) -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    base.join(".pluxa").join(format!("{}-profile", engine))
}

fn find_browser_binary(engine: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        let pf86 = std::env::var_os("ProgramFiles(x86)").map(PathBuf::from);
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let add_edge = |list: &mut Vec<PathBuf>| {
            if let Some(ref d) = pf86 {
                list.push(d.join("Microsoft\\Edge\\Application\\msedge.exe"));
            }
            if let Some(ref d) = pf {
                list.push(d.join("Microsoft\\Edge\\Application\\msedge.exe"));
            }
            if let Some(ref d) = local {
                list.push(d.join("Microsoft\\Edge\\Application\\msedge.exe"));
            }
            list.push(PathBuf::from("msedge.exe"));
        };
        let add_chrome = |list: &mut Vec<PathBuf>| {
            if let Some(ref d) = pf {
                list.push(d.join("Google\\Chrome\\Application\\chrome.exe"));
            }
            if let Some(ref d) = pf86 {
                list.push(d.join("Google\\Chrome\\Application\\chrome.exe"));
            }
            if let Some(ref d) = local {
                list.push(d.join("Google\\Chrome\\Application\\chrome.exe"));
            }
            list.push(PathBuf::from("chrome.exe"));
        };
        if engine == "chrome" {
            add_chrome(&mut candidates);
            add_edge(&mut candidates);
        } else {
            add_edge(&mut candidates);
            add_chrome(&mut candidates);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if engine == "edge" {
            candidates.push(PathBuf::from(
                "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            ));
            candidates.push(PathBuf::from(
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            ));
        } else {
            candidates.push(PathBuf::from(
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            ));
            candidates.push(PathBuf::from(
                "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            ));
        }
    }
    #[cfg(target_os = "linux")]
    {
        let bins = if engine == "edge" {
            ["microsoft-edge", "microsoft-edge-stable", "google-chrome", "chromium", "chromium-browser"]
        } else {
            ["google-chrome", "chromium", "chromium-browser", "microsoft-edge", "microsoft-edge-stable"]
        };
        for b in bins {
            for dir in ["/usr/bin", "/usr/local/bin", "/snap/bin"] {
                candidates.push(PathBuf::from(dir).join(b));
            }
        }
    }

    for path in &candidates {
        if path.is_absolute() && path.exists() {
            return Some(path.clone());
        }
    }
    candidates.into_iter().find(|p| !p.is_absolute())
}

async fn cdp_launch(port: u16, args: &Value) -> Result<Value> {
    // If CDP is already active on this port, reuse it (and optionally open URL in a new tab).
    if let Ok(status) = cdp_status(port).await {
        if status.get("connected").and_then(Value::as_bool) == Some(true) {
            if let Some(url) = args.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                let _ = cdp_navigate(port, &json!({ "url": url, "new_tab": true })).await;
            }
            let tabs = fetch_page_tabs(port).await.unwrap_or_default();
            return Ok(json!({
                "ok": true,
                "already_running": true,
                "port": port,
                "tabs": tabs
            }));
        }
    }

    let default_engine = if cfg!(windows) { "edge" } else { "chrome" };
    let engine = args
        .get("engine")
        .and_then(Value::as_str)
        .unwrap_or(default_engine)
        .to_ascii_lowercase();
    let bin = find_browser_binary(&engine)
        .ok_or_else(|| anyhow!("Could not locate Microsoft Edge or Google Chrome on this machine"))?;

    let profile_dir = pluxa_browser_profile_dir(&engine);
    std::fs::create_dir_all(&profile_dir)?;

    let mut cmd = std::process::Command::new(&bin);
    cmd.arg(format!("--remote-debugging-port={}", port))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check");
    if let Some(url) = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
    {
        cmd.arg(url);
    }

    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| anyhow!("Failed to launch '{}': {}", bin.display(), e))?;

    for _ in 0..32 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Ok(st) = cdp_status(port).await {
            if st.get("connected").and_then(Value::as_bool) == Some(true) {
                return Ok(json!({
                    "ok": true,
                    "launched": true,
                    "engine": engine,
                    "binary": bin.display().to_string(),
                    "profile_dir": profile_dir.display().to_string(),
                    "port": port,
                    "tabs": st.get("tabs").cloned().unwrap_or_else(|| json!([]))
                }));
            }
        }
    }

    Err(anyhow!(
        "Launched '{}' but CDP port {} did not become ready within 8 seconds.",
        bin.display(),
        port
    ))
}

struct CdpSession {
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next_id: u64,
}

impl CdpSession {
    async fn connect(ws_url: &str) -> Result<Self> {
        ensure!(
            ws_url.starts_with("ws://127.0.0.1:") || ws_url.starts_with("ws://localhost:"),
            "Refusing non-loopback CDP WebSocket URL"
        );
        let (ws, _) = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async(ws_url),
        )
        .await
        .map_err(|_| anyhow!("Timed out connecting to browser tab CDP WebSocket"))??;
        Ok(Self { ws, next_id: 1 })
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({
            "id": id,
            "method": method,
            "params": params
        });
        self.ws.send(Message::Text(payload.to_string())).await?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(anyhow!("CDP command '{}' timed out", method));
            }
            let msg = tokio::time::timeout(remaining, self.ws.next())
                .await
                .map_err(|_| anyhow!("CDP command '{}' timed out", method))?
                .ok_or_else(|| anyhow!("CDP WebSocket closed before '{}' completed", method))??;

            if let Message::Text(txt) = msg {
                let Ok(v) = serde_json::from_str::<Value>(&txt) else {
                    continue;
                };
                if v.get("id").and_then(Value::as_u64) == Some(id) {
                    if let Some(err) = v.get("error") {
                        return Err(anyhow!(
                            "CDP '{}' error: {}",
                            method,
                            err.get("message")
                                .and_then(Value::as_str)
                                .unwrap_or(&err.to_string())
                        ));
                    }
                    return Ok(v.get("result").cloned().unwrap_or_else(|| json!({})));
                }
            }
        }
    }

    async fn eval_value(&mut self, expression: &str) -> Result<Value> {
        let res = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "returnByValue": true,
                    "awaitPromise": true
                }),
            )
            .await?;
        if let Some(exc) = res.get("exceptionDetails") {
            let msg = exc
                .pointer("/exception/description")
                .or_else(|| exc.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("JavaScript evaluation failed");
            return Err(anyhow!("{}", msg));
        }
        Ok(res
            .pointer("/result/value")
            .cloned()
            .unwrap_or(Value::Null))
    }
}

async fn open_tab_session(port: u16, args: &Value) -> Result<(CdpTarget, CdpSession)> {
    let targets = fetch_cdp_targets(port).await?;
    let tab = pick_tab(
        &targets,
        args.get("target_id").and_then(Value::as_str),
        args.get("tab_match").and_then(Value::as_str),
    )?
    .clone();
    let session = CdpSession::connect(&tab.ws_url).await?;
    Ok((tab, session))
}

async fn cdp_navigate(port: u16, args: &Value) -> Result<Value> {
    let url = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
        .ok_or_else(|| anyhow!("Valid http:// or https:// 'url' is required"))?;

    let new_tab = args.get("new_tab").and_then(Value::as_bool).unwrap_or(false);
    let (target_id, mut session) = if new_tab {
        let client = cdp_http_client(8)?;
        let resp = client
            .put(format!("http://127.0.0.1:{}/json/new?{}", port, url))
            .send()
            .await?;
        ensure!(
            resp.status().is_success(),
            "Failed to open new browser tab (HTTP {})",
            resp.status()
        );
        let created: CdpTarget = resp.json().await?;
        let sess = CdpSession::connect(&created.ws_url).await?;
        (created.id, sess)
    } else {
        let (tab, mut sess) = open_tab_session(port, args).await?;
        let _ = sess.call("Page.enable", json!({})).await;
        sess.call("Page.navigate", json!({ "url": url })).await?;
        (tab.id, sess)
    };

    // Wait briefly for navigation & DOM readyState
    for _ in 0..24 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if let Ok(state) = session.eval_value("document.readyState").await {
            if state.as_str().is_some_and(|s| s == "complete" || s == "interactive") {
                break;
            }
        }
    }

    let info = session
        .eval_value("({ url: location.href, title: document.title, ready_state: document.readyState })")
        .await
        .unwrap_or_else(|_| json!({ "url": url }));

    Ok(json!({
        "ok": true,
        "target_id": target_id,
        "url": info.get("url").and_then(Value::as_str).unwrap_or(url),
        "title": info.get("title").and_then(Value::as_str).unwrap_or(""),
        "ready_state": info.get("ready_state").and_then(Value::as_str).unwrap_or("unknown")
    }))
}

async fn cdp_snapshot(port: u16, args: &Value) -> Result<Value> {
    let (tab, mut session) = open_tab_session(port, args).await?;
    let selector_json = serde_json::to_string(
        args.get("selector").and_then(Value::as_str).unwrap_or(""),
    )?;

    let js = format!(
        r#"(() => {{
  const sel = {selector_json};
  const root = sel ? (document.querySelector(sel) || document.body) : document.body;
  const clean = (s) => (s || '').replace(/\s+/g, ' ').trim();
  const text = clean(root ? root.innerText : '').slice(0, 16000);
  const links = [];
  const pdf_links = [];
  const seenHref = new Set();
  const isPdfLike = (a, txt, href) => {{
    const lhref = href.toLowerCase();
    const ltxt = txt.toLowerCase();
    if (a.hasAttribute('download')) return true;
    if (/\.pdf(\?|#|$)/i.test(lhref)) return true;
    if (/(panduan|download|unduh|berkas|dokumen|attachment|pedoman|file|pdf)/i.test(ltxt)) return true;
    if (/(download|unduh|panduan|berkas|attachment|pdf|get_file|file)/i.test(lhref)) return true;
    return false;
  }};
  const allA = Array.from((root || document).querySelectorAll('a[href]'));
  for (const a of allA) {{
    const href = a.href || '';
    if (!href || href.startsWith('javascript:') || href === '#') continue;
    const txt = clean(a.innerText || a.getAttribute('title') || a.getAttribute('aria-label') || '');
    const pdf = isPdfLike(a, txt, href);
    const row = a.closest('tr, li, .card, .panel, .list-group-item, article');
    const context = row ? clean(row.innerText).slice(0, 220) : '';
    if (links.length < 160) {{
      links.push({{ index: links.length + 1, text: txt.slice(0, 120), href, is_pdf: pdf }});
    }}
    if (pdf && !seenHref.has(href) && pdf_links.length < 100) {{
      seenHref.add(href);
      pdf_links.push({{ text: txt.slice(0, 120), href, context }});
    }}
  }}
  const tables = [];
  for (const tr of Array.from((root || document).querySelectorAll('table tr')).slice(0, 100)) {{
    const cells = Array.from(tr.querySelectorAll('th, td')).map(c => clean(c.innerText).slice(0, 180));
    const rowLinks = Array.from(tr.querySelectorAll('a[href]'))
      .map(a => ({{ text: clean(a.innerText || a.title || ''), href: a.href }}))
      .filter(l => l.href && !l.href.startsWith('javascript:'));
    if (cells.some(Boolean) || rowLinks.length) {{
      tables.push({{ cells, links: rowLinks }});
    }}
  }}
  const controls = [];
  for (const el of Array.from((root || document).querySelectorAll('button, input, select, textarea, [role="button"]')).slice(0, 100)) {{
    const tag = el.tagName.toLowerCase();
    const id = el.id || '';
    const name = el.getAttribute('name') || '';
    const type = el.getAttribute('type') || '';
    const txt = clean(el.innerText || el.value || el.getAttribute('placeholder') || el.getAttribute('aria-label') || '').slice(0, 100);
    const css = id ? ('#' + CSS.escape(id)) : (name ? `${{tag}}[name="${{name}}"]` : tag);
    controls.push({{ index: controls.length + 1, tag, type, text: txt, id, name, selector: css }});
  }}
  return {{
    title: document.title,
    url: location.href,
    ready_state: document.readyState,
    scroll_height: document.documentElement.scrollHeight,
    viewport_height: window.innerHeight,
    text,
    total_links: allA.length,
    pdf_links,
    tables,
    links,
    controls
  }};
}})()"#
    );

    let data = session.eval_value(&js).await?;
    Ok(json!({
        "ok": true,
        "target_id": tab.id,
        "snapshot": data
    }))
}

async fn cdp_click(port: u16, args: &Value) -> Result<Value> {
    let (tab, mut session) = open_tab_session(port, args).await?;
    let selector = args.get("selector").and_then(Value::as_str).unwrap_or("");
    let text = args.get("text").and_then(Value::as_str).unwrap_or("");
    ensure!(
        !selector.is_empty() || !text.is_empty(),
        "Provide 'selector' or 'text' for browser click"
    );

    let sel_json = serde_json::to_string(selector)?;
    let txt_json = serde_json::to_string(text)?;
    let js = format!(
        r#"(() => {{
  const sel = {sel_json};
  const txt = {txt_json}.trim().toLowerCase();
  let el = sel ? document.querySelector(sel) : null;
  if (!el && txt) {{
    const candidates = Array.from(document.querySelectorAll('a, button, [role="button"], input[type="submit"], input[type="button"], li, td'));
    el = candidates.find(c => (c.innerText || c.value || c.getAttribute('aria-label') || '').trim().toLowerCase() === txt)
      || candidates.find(c => (c.innerText || c.value || c.getAttribute('aria-label') || '').trim().toLowerCase().includes(txt));
  }}
  if (!el) return {{ clicked: false, error: 'Element not found' }};
  el.scrollIntoView({{ block: 'center', behavior: 'instant' }});
  el.click();
  return {{ clicked: true, tag: el.tagName.toLowerCase(), text: (el.innerText || el.value || '').trim().slice(0, 120), href: el.href || null }};
}})()"#
    );

    let res = session.eval_value(&js).await?;
    if res.get("clicked").and_then(Value::as_bool) != Some(true) {
        return Err(anyhow!(
            "{}",
            res.get("error")
                .and_then(Value::as_str)
                .unwrap_or("Element not found")
        ));
    }
    Ok(json!({ "ok": true, "target_id": tab.id, "result": res }))
}

async fn cdp_fill(port: u16, args: &Value) -> Result<Value> {
    let (tab, mut session) = open_tab_session(port, args).await?;
    let selector = args
        .get("selector")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("Missing 'selector' for browser fill"))?;
    let text = args.get("text").and_then(Value::as_str).unwrap_or("");
    let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(false);

    let sel_json = serde_json::to_string(selector)?;
    let txt_json = serde_json::to_string(text)?;
    let js = format!(
        r#"(() => {{
  const el = document.querySelector({sel_json});
  if (!el) return {{ filled: false, error: 'Input element not found' }};
  el.scrollIntoView({{ block: 'center', behavior: 'instant' }});
  el.focus();
  const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  if (setter) setter.call(el, {txt_json}); else el.value = {txt_json};
  el.dispatchEvent(new Event('input', {{ bubbles: true }}));
  el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  if ({submit} && el.form) el.form.requestSubmit ? el.form.requestSubmit() : el.form.submit();
  return {{ filled: true, tag: el.tagName.toLowerCase(), length: el.value.length }};
}})()"#
    );

    let res = session.eval_value(&js).await?;
    if res.get("filled").and_then(Value::as_bool) != Some(true) {
        return Err(anyhow!(
            "{}",
            res.get("error")
                .and_then(Value::as_str)
                .unwrap_or("Input element not found")
        ));
    }
    Ok(json!({ "ok": true, "target_id": tab.id, "result": res }))
}

async fn cdp_eval(port: u16, args: &Value) -> Result<Value> {
    let (tab, mut session) = open_tab_session(port, args).await?;
    let script = args
        .get("script")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| anyhow!("Missing 'script' for browser eval"))?;
    let value = session.eval_value(script).await?;
    Ok(json!({ "ok": true, "target_id": tab.id, "value": value }))
}

fn cookie_matches_url(cookie: &CdpCookie, url: &reqwest::Url) -> bool {
    if cookie.secure && url.scheme() != "https" {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host_l = host.to_ascii_lowercase();
    let dom = cookie.domain.trim_start_matches('.').to_ascii_lowercase();
    if dom.is_empty() {
        return false;
    }
    let domain_ok = if cookie.domain.starts_with('.') {
        host_l == dom || host_l.ends_with(&format!(".{}", dom))
    } else {
        host_l == dom || host_l.ends_with(&format!(".{}", dom))
    };
    if !domain_ok {
        return false;
    }
    let req_path = url.path();
    let cpath = if cookie.path.is_empty() {
        "/"
    } else {
        cookie.path.as_str()
    };
    req_path.starts_with(cpath)
}

fn build_cookie_header(cookies: &[CdpCookie], raw_url: &str) -> String {
    let Ok(parsed) = reqwest::Url::parse(raw_url) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for c in cookies {
        if cookie_matches_url(c, &parsed) {
            parts.push(format!("{}={}", c.name, c.value));
        }
    }
    parts.join("; ")
}

fn sanitize_filename(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    let cleaned: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .take(140)
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "download.bin".to_string()
    } else {
        cleaned
    }
}

fn filename_from_disposition_or_url(
    content_disposition: Option<&str>,
    url: &str,
    content_type: &str,
) -> String {
    if let Some(cd) = content_disposition {
        for part in cd.split(';') {
            let p = part.trim();
            if let Some(rest) = p.strip_prefix("filename*=").or_else(|| p.strip_prefix("FILENAME*=")) {
                let decoded = rest.split("''").nth(1).unwrap_or(rest).replace("%20", " ");
                let name = sanitize_filename(&decoded);
                if name != "download.bin" {
                    return ensure_pdf_ext(name, content_type);
                }
            }
            if let Some(rest) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("FILENAME=")) {
                let name = sanitize_filename(rest);
                if name != "download.bin" {
                    return ensure_pdf_ext(name, content_type);
                }
            }
        }
    }

    let url_no_query = url.split(['?', '#']).next().unwrap_or(url);
    let last_seg = url_no_query.rsplit('/').next().unwrap_or("");
    let name = sanitize_filename(&last_seg.replace("%20", " "));
    ensure_pdf_ext(name, content_type)
}

fn ensure_pdf_ext(mut name: String, content_type: &str) -> String {
    if content_type.to_ascii_lowercase().contains("application/pdf")
        && !name.to_ascii_lowercase().ends_with(".pdf")
    {
        if name == "download.bin" {
            return "document.pdf".to_string();
        }
        name.push_str(".pdf");
    }
    name
}

fn unique_dest_path(
    dir: &Path,
    filename: &str,
    used: &mut HashSet<String>,
    overwrite: bool,
) -> PathBuf {
    let base = sanitize_filename(filename);
    let key = base.to_ascii_lowercase();
    let base_path = dir.join(&base);
    if used.insert(key) && (overwrite || !base_path.exists()) {
        return base_path;
    }
    let (stem, ext) = match base.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{}", e)),
        _ => (base.clone(), String::new()),
    };
    for idx in 2..=999 {
        let cand = format!("{}_{}{}", stem, idx, ext);
        let cand_path = dir.join(&cand);
        if used.insert(cand.to_ascii_lowercase()) && (overwrite || !cand_path.exists()) {
            return cand_path;
        }
    }
    dir.join(format!("{}_{}{}", stem, uuid::Uuid::new_v4().simple(), ext))
}

/// Streams an HTTP response into a unique temporary file in `dest`'s parent directory,
/// checks write/flush/sync errors, and atomically publishes it to `dest`.
/// Any mid-stream or I/O failure deletes only the temporary file, preserving any pre-existing `dest`.
pub(crate) async fn stream_response_to_path_atomic(
    mut resp: reqwest::Response,
    dest: &Path,
    max_bytes: u64,
    overwrite: bool,
) -> Result<(u64, String)> {
    if !overwrite && tokio::fs::try_exists(dest).await.unwrap_or(false) {
        return Err(anyhow!(
            "Destination '{}' already exists (set overwrite=true to replace it)",
            dest.display()
        ));
    }

    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    tokio::fs::create_dir_all(parent).await?;

    let tmp_name = format!(".pluxa-dl-{}.tmp", uuid::Uuid::new_v4().simple());
    let tmp_path = parent.join(tmp_name);

    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .await?;

    let mut total: u64 = 0;
    let mut hasher = Sha256::new();

    let write_result: Result<()> = async {
        while let Some(bytes) = resp.chunk().await? {
            total += bytes.len() as u64;
            if total > max_bytes {
                return Err(anyhow!(
                    "File exceeded {} MB limit",
                    max_bytes / (1024 * 1024)
                ));
            }
            hasher.update(&bytes);
            file.write_all(&bytes).await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        Ok(())
    }
    .await;

    drop(file);

    if let Err(err) = write_result {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(err);
    }

    let publish_result: Result<()> = async {
        if overwrite {
            tokio::fs::rename(&tmp_path, dest).await?;
            Ok(())
        } else {
            #[cfg(unix)]
            {
                tokio::fs::hard_link(&tmp_path, dest).await.map_err(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        anyhow!(
                            "Destination '{}' already exists (set overwrite=true to replace it)",
                            dest.display()
                        )
                    } else {
                        anyhow!(e)
                    }
                })?;
                let _ = tokio::fs::remove_file(&tmp_path).await;
                Ok(())
            }
            #[cfg(not(unix))]
            {
                if tokio::fs::try_exists(dest).await.unwrap_or(false) {
                    return Err(anyhow!(
                        "Destination '{}' already exists (set overwrite=true to replace it)",
                        dest.display()
                    ));
                }
                tokio::fs::rename(&tmp_path, dest).await?;
                Ok(())
            }
        }
    }
    .await;

    if let Err(err) = publish_result {
        let _ = tokio::fs::remove_file(&tmp_path).await;
        return Err(err);
    }

    Ok((total, format!("{:x}", hasher.finalize())))
}

async fn cdp_download(port: u16, args: &Value, guard: &Guard) -> Result<Value> {
    guard.ensure_write_allowed()?;
    let (tab, mut session) = open_tab_session(port, args).await?;

    let mut urls: Vec<String> = Vec::new();
    if let Some(u) = args.get("url").and_then(Value::as_str).map(str::trim) {
        if !u.is_empty() {
            urls.push(u.to_string());
        }
    }
    if let Some(arr) = args.get("urls").and_then(Value::as_array) {
        for v in arr {
            if let Some(u) = v.as_str().map(str::trim) {
                if !u.is_empty() && !urls.iter().any(|existing| existing == u) {
                    urls.push(u.to_string());
                }
            }
        }
    }
    ensure!(!urls.is_empty(), "Provide 'url' or 'urls' for browser download");
    ensure!(
        urls.len() <= MAX_BATCH_DOWNLOADS,
        "At most {} URLs may be downloaded per call",
        MAX_BATCH_DOWNLOADS
    );
    for u in &urls {
        ensure!(
            u.starts_with("http://") || u.starts_with("https://"),
            "Unsupported download URL '{}': only http:// and https:// are allowed",
            u
        );
    }

    let overwrite = args
        .get("overwrite")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    // Grab live session cookies (including HttpOnly) + User-Agent + Referer from the open browser tab
    let cookie_res = match session
        .call("Network.getCookies", json!({ "urls": urls }))
        .await
    {
        Ok(v) => v,
        Err(_) => session.call("Storage.getCookies", json!({})).await.unwrap_or_else(|_| json!({})),
    };
    let cookies: Vec<CdpCookie> = cookie_res
        .get("cookies")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();

    let meta = session
        .eval_value("({ ua: navigator.userAgent, href: location.href })")
        .await
        .unwrap_or_else(|_| json!({}));
    let ua = meta
        .get("ua")
        .and_then(Value::as_str)
        .unwrap_or("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36");
    let referer = meta
        .get("href")
        .and_then(Value::as_str)
        .unwrap_or(tab.url.as_str());

    let explicit_path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let dest_dir = match args
        .get("dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(d) => guard.resolve_path(d)?,
        None => guard.resolve_path("downloads")?,
    };
    tokio::fs::create_dir_all(&dest_dir).await?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent(ua)
        .build()?;

    let mut downloaded = Vec::new();
    let mut failed = Vec::new();
    let mut used_names = HashSet::new();

    for url in &urls {
        let cookie_hdr = build_cookie_header(&cookies, url);
        let mut req = client.get(url).header(reqwest::header::REFERER, referer);
        if !cookie_hdr.is_empty() {
            req = req.header(reqwest::header::COOKIE, cookie_hdr);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                failed.push(json!({ "url": url, "error": e.to_string() }));
                continue;
            }
        };
        let status = resp.status();
        if !status.is_success() {
            failed.push(json!({ "url": url, "status": status.as_u16(), "error": format!("HTTP {}", status) }));
            continue;
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let content_disp = resp
            .headers()
            .get(reqwest::header::CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);

        let dest = if urls.len() == 1 {
            if let Some(p) = explicit_path {
                guard.resolve_path(p)?
            } else {
                let fname = filename_from_disposition_or_url(
                    content_disp.as_deref(),
                    url,
                    &content_type,
                );
                unique_dest_path(&dest_dir, &fname, &mut used_names, overwrite)
            }
        } else {
            let fname =
                filename_from_disposition_or_url(content_disp.as_deref(), url, &content_type);
            unique_dest_path(&dest_dir, &fname, &mut used_names, overwrite)
        };

        let (total, sha256) = match stream_response_to_path_atomic(
            resp,
            &dest,
            MAX_DOWNLOAD_BYTES,
            overwrite,
        )
        .await
        {
            Ok(res) => res,
            Err(err) => {
                failed.push(json!({ "url": url, "error": err.to_string() }));
                continue;
            }
        };

        let warning = if content_type.to_ascii_lowercase().contains("text/html") {
            Some("Response was HTML instead of a binary document (session may need login or URL may be a viewer page)")
        } else {
            None
        };

        downloaded.push(json!({
            "url": url,
            "path": dest.display().to_string(),
            "bytes": total,
            "content_type": content_type,
            "sha256": sha256,
            "warning": warning
        }));
    }

    Ok(json!({
        "ok": failed.is_empty(),
        "target_id": tab.id,
        "cookies_used": cookies.len(),
        "dir": dest_dir.display().to_string(),
        "downloaded_count": downloaded.len(),
        "failed_count": failed.len(),
        "downloaded": downloaded,
        "failed": failed
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpListener;

    #[test]
    fn builds_cookie_header_respecting_domain_path_and_secure() {
        let cookies = vec![
            CdpCookie {
                name: "PHPSESSID".into(),
                value: "abc123".into(),
                domain: ".ugm.ac.id".into(),
                path: "/".into(),
                secure: true,
            },
            CdpCookie {
                name: "other".into(),
                value: "nope".into(),
                domain: "example.com".into(),
                path: "/".into(),
                secure: false,
            },
        ];
        assert_eq!(
            build_cookie_header(&cookies, "https://simaster.ugm.ac.id/hibah/panduan.pdf"),
            "PHPSESSID=abc123"
        );
        assert_eq!(
            build_cookie_header(&cookies, "http://simaster.ugm.ac.id/hibah/panduan.pdf"),
            ""
        );
    }

    #[test]
    fn infers_clean_filenames_from_disposition_and_url() {
        assert_eq!(
            filename_from_disposition_or_url(
                Some("attachment; filename=\"Panduan Hibah 2026.pdf\""),
                "https://simaster.ugm.ac.id/hibah/download?id=42",
                "application/pdf"
            ),
            "Panduan Hibah 2026.pdf"
        );
        assert_eq!(
            filename_from_disposition_or_url(
                None,
                "https://simaster.ugm.ac.id/hibah/get_file?id=7",
                "application/pdf"
            ),
            "get_file.pdf"
        );
        assert_eq!(
            filename_from_disposition_or_url(
                Some("attachment; filename=\"../../evil.pdf\""),
                "https://example.com/a",
                "application/pdf"
            ),
            "evil.pdf"
        );
    }

    #[test]
    fn picks_matching_web_tab_first() {
        let targets = vec![
            CdpTarget {
                id: "1".into(),
                title: "DevTools".into(),
                url: "devtools://devtools/bundled/inspector.html".into(),
                target_type: "page".into(),
                ws_url: "ws://127.0.0.1:9222/devtools/page/1".into(),
            },
            CdpTarget {
                id: "2".into(),
                title: "Simaster - Hibah".into(),
                url: "https://simaster.ugm.ac.id/hibah/hibah/".into(),
                target_type: "page".into(),
                ws_url: "ws://127.0.0.1:9222/devtools/page/2".into(),
            },
        ];
        assert_eq!(pick_tab(&targets, None, None).unwrap().id, "2");
        assert_eq!(pick_tab(&targets, None, Some("simaster")).unwrap().id, "2");
        assert_eq!(pick_tab(&targets, Some("1"), None).unwrap().id, "1");
    }

    #[tokio::test]
    async fn atomic_download_preserves_existing_file_on_midstream_failure_and_respects_overwrite() {
        let dir = std::env::temp_dir().join(format!("pluxa-atomic-dl-{}", uuid::Uuid::new_v4()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let dest = dir.join("important.pdf");
        tokio::fs::write(&dest, b"existing-precious-data").await.unwrap();

        // 1. Mid-stream truncated TCP response while overwrite=true must preserve existing file and leave no .tmp behind.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 512];
            let _ = sock.read(&mut req_buf).await;
            let header = "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nContent-Type: application/pdf\r\n\r\npartial-bytes";
            sock.write_all(header.as_bytes()).await.unwrap();
            let _ = sock.shutdown().await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let resp = client
            .get(format!("http://{}/truncated.pdf", addr))
            .send()
            .await
            .unwrap();
        let err = stream_response_to_path_atomic(resp, &dest, MAX_DOWNLOAD_BYTES, true)
            .await
            .unwrap_err();
        server.await.unwrap();
        assert!(!err.to_string().is_empty());
        assert_eq!(
            tokio::fs::read(&dest).await.unwrap(),
            b"existing-precious-data"
        );
        // Ensure no leftover .tmp files in directory
        let mut entries = tokio::fs::read_dir(&dir).await.unwrap();
        let mut names = Vec::new();
        while let Some(e) = entries.next_entry().await.unwrap() {
            names.push(e.file_name().to_string_lossy().to_string());
        }
        assert_eq!(names, vec!["important.pdf"]);

        // 2. Complete response with overwrite=false refuses to clobber existing file.
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let server2 = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener2.accept().await.unwrap();
                let mut req_buf = [0u8; 512];
                let _ = sock.read(&mut req_buf).await;
                let body = b"fresh-complete-pdf";
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/pdf\r\n\r\n",
                    body.len()
                );
                sock.write_all(header.as_bytes()).await.unwrap();
                sock.write_all(body).await.unwrap();
                let _ = sock.shutdown().await;
            }
        });

        let resp_no_ow = client
            .get(format!("http://{}/ok.pdf", addr2))
            .send()
            .await
            .unwrap();
        let err_no_ow = stream_response_to_path_atomic(resp_no_ow, &dest, MAX_DOWNLOAD_BYTES, false)
            .await
            .unwrap_err();
        assert!(err_no_ow.to_string().contains("overwrite=true"));
        assert_eq!(
            tokio::fs::read(&dest).await.unwrap(),
            b"existing-precious-data"
        );

        // 3. Complete response with overwrite=true replaces atomically.
        let resp_ow = client
            .get(format!("http://{}/ok.pdf", addr2))
            .send()
            .await
            .unwrap();
        let (bytes, _sha) =
            stream_response_to_path_atomic(resp_ow, &dest, MAX_DOWNLOAD_BYTES, true)
                .await
                .unwrap();
        server2.await.unwrap();
        assert_eq!(bytes, 18);
        assert_eq!(
            tokio::fs::read(&dest).await.unwrap(),
            b"fresh-complete-pdf"
        );

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
