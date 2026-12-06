# Kaggle extension for Pluxa

Deploy the Kaggle adapter beside the Pluxa Hub as a separate, private service. Register it once in **Integrations → Kaggle template** using the reserved slug `kaggle`. This keeps all Kaggle tools administrator-only. The adapter can hold several authorized Kaggle accounts and exposes `kaggle-accounts`, `kaggle-status`, and `kaggle-files`. It reads status and output-file metadata. Notebook execution and output import are separate features.

## Configure accounts

Generate one service credential per approved account using [Kaggle API Settings](https://www.kaggle.com/settings/api). With two accounts, an example service environment is:

| Key | Example or source |
| --- | --- |
| `PLUXA_KAGGLE_ACCOUNTS` | `{"lab-a":["team-a/baseline"],"lab-b":["team-b/validation"]}` |
| `PLUXA_KAGGLE_TOKEN_LAB_A` | Kaggle API token for `lab-a` |
| `PLUXA_KAGGLE_TOKEN_LAB_B` | Kaggle API token for `lab-b` |
| `PLUXA_KAGGLE_EXTENSION_TOKEN` | Separate random URL-safe bearer token with at least 32 characters |

Aliases use lower-case letters, digits and hyphens and start with a letter. The token key is derived by uppercasing the alias and replacing hyphens with underscores. Each alias has its own exact `owner/slug` allowlist. Calls with multiple accounts require an explicit alias. A missing secret prevents startup. Rotate credentials in the adapter's secret store and restart the adapter. The MCP account list returns aliases and notebook counts.

Existing single-account installs can continue to use `PLUXA_KAGGLE_NOTEBOOKS` and the standard Kaggle CLI credentials. The implicit alias in this mode is `default`.

## Oracle development

1. Install the official Kaggle CLI in the adapter runtime. Run the adapter under a dedicated service identity or in a separate non-root container. Store credentials in a protected secret store or a root-owned environment file with mode `0600`. Give each Kaggle account access to the minimum necessary notebooks.
2. Attach the adapter to a private Podman network accessible from the Hub. Permit outbound Kaggle API access and avoid publishing an ingress port. The adapter defaults to `127.0.0.1:8710`. For a private container network, bind inside the container with `python3 extensions/kaggle/server.py --bind 0.0.0.0`. Use TLS for cross-host traffic. The adapter needs writable temporary storage for per-call Kaggle configuration.
3. Register one entry in Pluxa with name **Kaggle Research**, slug `kaggle`, the private service's `/mcp` and `/health` URLs, and the extension bearer token. No public `kaggle.pluxa.tech` hostname is required. Kaggle account tokens stay with the adapter.
4. In MCP diagnostics as an admin, run `kaggle-accounts`, then `kaggle-status` with `{"account":"lab-a","notebook":"team-a/baseline"}`. Confirm the same notebook is denied under another alias and that a standard Pluxa account cannot discover the extension. `/health` checks adapter availability. Test an authorized notebook to verify the Kaggle credential.

[Official Kaggle authentication](https://github.com/Kaggle/kaggle-cli/blob/main/docs/README.md#authentication) · [Notebook commands](https://github.com/Kaggle/kaggle-cli/blob/main/docs/kernels.md)

## Self-service accounts in Console

The Console shows **Kaggle accounts** under **Integrations**. Each signed-in user owns the connections they create. Saving a connection stores its display name, notebook reference and an encrypted credential. Test connection calls the private adapter with that owner's credential. Disconnect removes the stored connection. Revoke the corresponding token in Kaggle if it should stop working elsewhere as well.

Enable the self-service path with these service settings:

| Service | Setting | Value |
| --- | --- | --- |
| Hub | `PLUXA_KAGGLE_CHECK_URL` | Private adapter URL ending in `/connection/check` |
| Hub and adapter | `PLUXA_KAGGLE_CONNECTION_BEARER` | Same independent random URL-safe bearer secret of at least 32 characters |
| Hub | `PLUXA_KAGGLE_STORAGE_KEY` | Base64-encoded random 32-byte AES-256 key. Store with the operational secrets and retain for database recovery. |

The adapter can run with only `PLUXA_KAGGLE_CONNECTION_BEARER` when static administrator tools are unnecessary. If both paths are enabled, use distinct bearer secrets. Keep this adapter on a private network accessible to the Hub. The check URL is deployment configuration. The account form asks for a notebook identifier and Kaggle API token. Private notebook checks are a useful way to verify actual account access.

The self-service path supports connection management and read-only verification. Workflow dispatch, durable Kaggle jobs and artifact imports require an additional execution workflow. Existing administrator MCP tools continue to use their static account configuration.
