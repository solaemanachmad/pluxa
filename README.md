# Pluxa

A self-hosted control plane and MCP hub for paired machines, Kaggle compute, and AI assistants.

Pluxa combines a Rust relay hub, a lightweight cross-platform device agent, and an embedded Svelte 5 console. It lets operators and MCP-compatible AI clients inspect devices, transfer files, run notebooks on Kaggle GPU or TPU hardware, and connect external MCP services from a single workspace.

---

## Capabilities

- **Machines** — Pair Windows, macOS, and Linux devices over an outbound encrypted tunnel with scoped Read, Workspace, or Full access. Browse files, transfer across devices, open a live terminal, or inspect the desktop screen.
- **Compute** — Connect Kaggle and GitHub accounts to launch reproducible parallel runs pinned to Git commit SHAs across public or private repositories. Edit Kaggle notebooks directly in a full-page CodeMirror workspace with live session polling, formatted logs, and one-click output downloads. Browse personal, private, shared, and public Kaggle datasets.
- **Jobs** — Track device inspections and cloud runs with timeline events, status updates, and downloadable output files.
- **Integrations** — Manage encrypted account tokens, register remote MCP extensions such as [pluxa-research](https://github.com/solaemanachmad/pluxa-research), and author reusable Agent Skills.
- **AI Clients** — Expose devices, compute tools, extensions, and skills over Streamable HTTP MCP with OAuth 2.0 for Claude, ChatGPT, Gemini, Cursor, and other MCP clients.

---

## Architecture

```text
pluxa/
├── crates/
│   ├── proto/     # Shared JSON-RPC, WebSocket frame, and policy types
│   ├── hub/       # Axum API server, PostgreSQL store, OAuth 2.0, MCP broker, Kaggle & GitHub clients
│   └── agent/     # Single-binary device agent for Windows, macOS, and Linux
├── web/           # Svelte 5 + Vite console embedded into the hub binary
├── compose.yml    # Production stack: Caddy, PostgreSQL, Hub, and Sandbox
└── Caddyfile      # Automatic HTTPS routing
```

---

## Self-Hosting

### 1. Configure DNS

Point your root domain and MCP subdomain to your server's public IPv4 address:

| Record | Host | Value |
| --- | --- | --- |
| A | `@` | `<SERVER_IP>` |
| A | `mcp` | `<SERVER_IP>` |

### 2. Start the stack

Open TCP ports `80` and `443` on your host firewall, install Docker, then launch the stack:

```bash
git clone https://github.com/solaemanachmad/pluxa.git ~/pluxa
cd ~/pluxa
cat <<'EOF' > .env
PLUXA_TOKEN=replace-with-strong-secret
PLUXA_KAGGLE_STORAGE_KEY=$(openssl rand -base64 32)
POSTGRES_PASSWORD=replace-with-db-password
EOF
docker compose -f compose.yml up -d --build
```

### 3. Pair a machine

Sign in to your Console, open **Machines**, choose **Add machine**, and run the generated one-line installer on Windows, macOS, or Linux.

### 4. Connect an AI client

Add your MCP endpoint as a remote HTTP MCP server and complete OAuth 2.0 sign-in in the browser:

```text
https://mcp.pluxa.tech/mcp
```

---

## Development

```bash
# Run Rust tests
cargo test -p hub

# Build the frontend bundle
npm --prefix web install
npm --prefix web run build
```

Production deployments are automated via `.github/workflows/deploy.yml`, which builds the Windows and macOS agent binaries and updates the host stack on every merge to `main`.
