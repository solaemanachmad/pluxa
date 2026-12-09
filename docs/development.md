# Development deployment

Target: https://dev.pluxa.tech. This is a separate Compose project with a dedicated database, volume and network. Never reuse production credentials or data.

Prerequisites: authorized Docker host, DNS record for dev.pluxa.tech, private ingress access, and dedicated development credentials supplied outside Git. Use a URL-safe database password. Verify external integration endpoints are disabled or isolated before startup.

Validate with `docker compose -f compose.dev.yml config --quiet`, then build and start with `docker compose -f compose.dev.yml up -d --build` on the authorized development host only. The hub binds to host loopback port 18080. Configure a separately reviewed HTTPS reverse proxy for dev.pluxa.tech to that port; do not replace production routing. Restrict access before exposing the service.

Check service health and logs, then test login, pairing, MCP and WebSocket connections using development-only accounts and agents. Roll back to the previous reviewed image if checks fail. Do not merge or deploy main as part of this process.

Sandbox validation is limited: Docker and public ingress are not available on the current agent. Live deployment requires host access and DNS configuration.

## Local regression check

Run `npm ci` and `npm run build` in `web/`, then run `cargo test --workspace --locked` and `cargo build --workspace --locked` at the repository root. Supply a fresh disposable PostgreSQL database through `DATABASE_URL` and run `python3 tests/phase1_smoke.py`. The test starts a hub on loopback port 18439 and launches an ephemeral agent. It exercises account bootstrap, pairing, authenticated MCP calls, workspace access, PKCE exchange, replay rejection, and device revocation.

## Pairing and execution policy

Upgrade the hub and agents together. Pairing returns a separate claim secret to the requesting agent. The operator enters the displayed pairing code in the console. The agent sends its secret in the `X-Pluxa-Pair-Claim` header to claim the issued credential once. Paired credentials are bound to the device ID and access mode. Changing access mode requires pairing again.

Readonly and workspace modes restrict paths to the configured workspace and deny shell execution. Full mode grants remote commands the agent account's operating-system permissions and requires explicit owner opt-in. Give restricted agents a dedicated workspace and avoid sharing write access to that directory with unrelated local users or processes. Restricted filesystem operations resolve against the directory handle opened at agent startup. Restricted agents on Linux, macOS, and Windows reject hard-linked and special files. Use a dedicated workspace on a local filesystem.

OAuth authorization requires a verified account, exact registered redirect URI and an S256 challenge. Token exchange checks the client, redirect and verifier before atomically consuming the authorization code and creating the MCP-only session. Existing insecure redirect registrations require replacement.

The hub uses the SQLx PostgreSQL driver with native TLS support. For a database reached over a shared network, require certificate and hostname verification with `sslmode=verify-full` and provision the appropriate CA trust.


## Release gates

Before promotion, validate the same commit in development. Confirm the homepage and Console at mobile, tablet, and desktop widths. Verify pairing, workspace isolation, and both discovery and direct invocation of private MCP tools using separate administrator and ordinary accounts. Exercise the actual OAuth flow for each supported MCP client, and test rollback with a current PostgreSQL backup.

New extensions default to administrator-only. Existing integrations retain their configured visibility. Use the registered tool names returned by MCP discovery. Simple slugs keep names such as `kaggle-status`. Hyphenated slugs use a double underscore separator, such as `research-lab__run-status`, so the Hub can distinguish the extension slug from the tool name.

Production promotion also requires a reviewed deployment workflow for the target environment, scoped MCP client grants, and a complete job lifecycle for each advertised workflow. Record the deployed SHA and rollback image before switching services.


## Account administration and pairing

Set `PLUXA_SUPER_ADMIN_EMAIL` to an existing verified administrator email to grant platform-wide audit visibility. The user remains an administrator in PostgreSQL and inherits the super-admin capability only on Hubs configured with this value. Operator and MCP credentials keep the same device ownership rules.

For public registration, configure `PLUXA_SIGNUP=true`, `PLUXA_SIGNUP_REQUIRE_EMAIL=true`, a development-specific `RESEND_API_KEY`, and a verified `MAIL_FROM`. Remove any development proxy block on the registration route only after a verification email has been delivered successfully. Keep the existing development database.
