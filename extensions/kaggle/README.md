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

## Self-service with official Kaggle MCP

In **Integrations → Kaggle accounts**, add a Kaggle API token (KGAT) and verify
the account. Core uses the official `https://www.kaggle.com/mcp` endpoint for
account discovery, notebooks, dataset search, submission, status and outputs.
Pluxa's MCP tools use the same owner-scoped account and run records as the Console.
The static administrator adapter above is independent of this integration.

- Set `PLUXA_KAGGLE_STORAGE_KEY` to the existing base64-encoded 32-byte
  encryption key. Keep this key across revisions to preserve saved tokens.
- The Hub needs outbound HTTPS to `www.kaggle.com` and
  `raw.githubusercontent.com`. The old self-service check URL and adapter
  bearer are not used by the Hub. A loopback-only MCP override is available
  for integration testing via `PLUXA_KAGGLE_MCP_URL`.
- Replace legacy credentials via Edit with a KGAT token. Verification derives
  the username from owned notebook references returned by Kaggle. If there is
  no owned notebook, create one directly in Kaggle first.
- For execution, enter a public GitHub repository as `owner/repo`, the path
  to an nbformat 4 notebook, and a full 40-character commit SHA. Pluxa reads
  the original notebook bytes at that commit. Target updates require an
  owned private Python notebook and preserve its existing dataset references.
  New notebooks are private and require Kaggle to confirm the target is absent.
- Dataset search opens catalog entries in Kaggle. Runs track the specific
  returned notebook version. An uncertain submission requires manual review
  and is not replayed automatically.

See the [official Kaggle MCP tools and authentication](https://www.kaggle.com/docs/mcp).
