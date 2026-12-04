# Pluxa (`pluxa.tech`) — Universal Multi-Device Remote MCP Hub & 9Router Stack

A lightweight, high-performance **Cloud Relay MCP Hub (`hub`) + Multi-Device Agent (`agent`)** written in **Rust** with an embedded **Svelte 5** dashboard. Designed for self-hosting on **Oracle Cloud** under **`pluxa.tech`** (`mcp.pluxa.tech` & `router.pluxa.tech`) to securely connect workstations, lab machines, and Docker containers to any AI assistant.

### Platform scope

Pluxa manages paired devices, access policy, job history, and artifacts. The Hub exposes those capabilities through MCP for AI clients and through the Console for operators. Agent-advertised capabilities determine whether the Console offers live terminal or desktop actions.

Use an established remote desktop client such as RustDesk for operator-driven remote sessions. Use an AI computer-use client such as Hermes when a model needs to operate a desktop. Keep these sessions under the chosen client's connection and consent controls. Pluxa's built-in Screen feature remains available on agents that advertise it.

Research services can extend the Hub through MCP. The [Kaggle extension](extensions/kaggle/README.md) is an example for administrator-scoped notebook status and output metadata.

### Supported AI Clients & LLMs
- **WorkBuddy (Tencent WorkBuddy / CodeBuddy)**
- **Claude (Claude.ai Web, Claude Desktop, Claude Code CLI)**
- **ChatGPT (Custom MCP Connectors)**
- **Gemini (Antigravity, Gemini CLI) & Qwen (Qwen-Agent / Qwen Coder)**
- **Cursor, Windsurf, Cline, Roo Code, OpenWebUI**
- **9Router** (`https://router.pluxa.tech/v1` — Unified Multi-Provider LLM Proxy, Auto-Fallback & Token Saver)

---

## Project Structure (Clean Single-Word Filenames)

```text
pluxa/
├── Cargo.toml                # Cargo Workspace
├── Caddyfile                 # Auto-HTTPS routing for pluxa.tech, mcp.pluxa.tech, router.pluxa.tech
├── Dockerfile                # Multi-stage build (Svelte 5 + Rust Hub & Agent)
├── compose.yml               # Cloud Stack: Caddy + Pluxa Hub + 9Router + Sandbox Container
├── .github/workflows/
│   └── deploy.yml            # CI/CD: Auto-builds Windows/Linux agents & deploys to Oracle Cloud
├── crates/
│   ├── proto/                # JSON-RPC 2.0 MCP types, WebSocket frames, & Access policies
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── mcp.rs
│   │       ├── frame.rs
│   │       └── policy.rs
│   ├── hub/                  # Cloud Relay & MCP Broker
│   │   └── src/
│   │       ├── main.rs
│   │       ├── config.rs
│   │       ├── auth.rs       # Pairing Code (PLX-XXXX) & Token Verification
│   │       ├── registry.rs   # Multi-Device Routing & Registry
│   │       ├── relay.rs      # Outbound WebSocket Multiplexer
│   │       ├── mcp.rs        # Streamable HTTP MCP Endpoint (/mcp)
│   │       └── portal.rs     # Embedded Svelte 5 Dashboard & Bootstrap Endpoints
│   └── agent/                # Zero-Dependency Single-Binary Agent
│       └── src/
│           ├── main.rs
│           ├── cli.rs        # Flags: --name, --mode, --workspace, --ephemeral
│           ├── guard.rs      # Policy Enforcer (readonly / workspace / full)
│           ├── pair.rs       # Interactive Device Code Pairing
│           ├── tunnel.rs     # Auto-Reconnecting Outbound WebSocket
│           └── modules/      # Plug-and-Play `Module` Trait Architecture
│               ├── mod.rs
│               ├── fs.rs     # fs_list, fs_read, fs_write
│               ├── shell.rs  # shell_exec, sys_info
│               └── bridge.rs # Extensible Plugin Template
└── web/                      # Svelte 5 + Vite Dashboard Source
    ├── package.json
    ├── vite.config.js
    ├── index.html
    ├── install.ps1
    ├── install.sh
    └── src/
        ├── main.js
        ├── app.css
        └── App.svelte
```

---

## Step-by-Step Deployment Guide (`pluxa.tech` + GitHub + Oracle Cloud)

### Step 1: Push This Project to Your GitHub Repository
```bash
cd pluxa
git init
git add .
git commit -m "Initial Pluxa MCP Hub and Agent release"
git branch -M main
git remote add origin https://github.com/<your-username>/pluxa.git
git push -u origin main
```

### Step 2: Configure Namecheap DNS for `pluxa.tech`
In Namecheap → **Domain List** → `pluxa.tech` → **Manage** → **Advanced DNS**, add 3 **A Records** pointing to your Oracle Cloud VM Public IPv4 address:
- **`A Record`** | Host: `@` | Value: `<ORACLE_PUBLIC_IP>`
- **`A Record`** | Host: `mcp` | Value: `<ORACLE_PUBLIC_IP>`
- **`A Record`** | Host: `router` | Value: `<ORACLE_PUBLIC_IP>`

### Step 3: Prepare Oracle Cloud VM (Ubuntu)
1. In **Oracle Cloud Console** (VCN → Security Lists → Ingress Rules), allow TCP ports **`80`** and **`443`** (0.0.0.0/0).
2. SSH into your Oracle Cloud VM and install Docker + open OS firewall ports:
   ```bash
   curl -fsSL https://get.docker.com | sh
   sudo usermod -aG docker $USER
   sudo iptables -I INPUT -p tcp --dport 80 -j ACCEPT
   sudo iptables -I INPUT -p tcp --dport 443 -j ACCEPT
   sudo netfilter-persistent save || true
   ```
3. Clone your GitHub repository and start the stack:
   ```bash
   git clone https://github.com/<your-username>/pluxa.git ~/pluxa
   cd ~/pluxa
   echo "PLUXA_TOKEN=your-strong-master-token" > .env
   docker compose -f compose.yml up -d --build
   ```

### Step 4: Enable Automatic GitHub Actions Deployment (Optional)
In your GitHub repository → **Settings → Secrets and variables → Actions**, add:
- `ORACLE_HOST`: Your Oracle Cloud Public IP (or `mcp.pluxa.tech`)
- `ORACLE_USER`: `ubuntu`
- `ORACLE_SSH_KEY`: Your private SSH key for Oracle Cloud

Now every `git push` to `main` automatically compiles Windows/Linux agent binaries and updates your Oracle Cloud server!
