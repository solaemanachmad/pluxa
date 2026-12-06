# Kaggle execution provider for Pluxa Core

**Status** · Proposed  
**Baseline** · Pluxa development revision `57f1372`

## Decision

Implement Kaggle as a typed execution provider in Core backed by the existing private Kaggle adapter. The Console and authenticated MCP tools call the same Core application service. Core owns user identity, policy, approval, durable execution, and the audit trail. The adapter owns Kaggle protocols. W&B owns research artifact versions and lineage when configured.

Keep deployment on the existing Oracle development host. Reuse the Hub, PostgreSQL, and a non-root adapter container without a published port. Kaggle supplies compute. No additional VM or public hostname is required for the initial provider.

```mermaid
flowchart LR
    UI["Pluxa Console"] --> CORE["Core · auth, policy, execution"]
    MCP["Authenticated MCP tools"] --> CORE
    CORE --> DB["PostgreSQL · accounts, runs, events"]
    CORE --> AD["Private Kaggle adapter"]
    AD --> KG["Kaggle · notebooks and compute"]
    KG --> WB["Private W&B project · optional"]
    CORE --> WB
```

## What exists today

- `kaggle_connections` stores an owner, encrypted token, and one notebook per connection. The Console supports add, edit, disconnect, and read-only verification.
- **Kaggle Template** prepares an administrator-only generic MCP extension for static adapter accounts and notebook allowlists. It does not take the identity of a signed-in Pluxa user.
- `runs` and `run_events` already model provider execution, leases, reconciliation, and history. The current submission route accepts GitHub Actions only. The existing provider contract carries GitHub-specific request and correlation data, so reuse its lifecycle and extract provider-specific submission inputs before adding Kaggle.
- Device jobs own commands addressed to agents. A Kaggle run has its own external identity and needs no device or agent.

## Contract and ownership

| Component | Owns |
| --- | --- |
| Core account service | Pluxa owner ID, verified Kaggle identity, encrypted credential and key version, connection state, optional notebook preferences |
| Core run service | Actor, connection ID, action, source and revision, target, accelerator, approval, idempotency, lifecycle, and events |
| Private adapter | Authentication against Kaggle, notebook list and pagination, submit, status, and supported output operations via the official Kaggle client |
| Console and MCP | User input and presentation of the same Core results. Neither receives the stored Kaggle token |
| W&B | Private run and artifact project, versioned artifact data, and lineage |

### Accounts and notebook selection

Create one account connection per Pluxa owner and verified Kaggle identity. A Pluxa user can add several Kaggle identities. Verify account authentication without requiring a notebook, using the official client authentication flow. Obtain identity from Kaggle, never from a user-typed username. Keep notebook verification as a separate check.

List notebooks owned by that identity with the official paginated operation. Accept an exact Kaggle notebook reference for an authorized shared notebook and check it at Kaggle before use. The picker only displays account-scoped results. Favorite or default notebooks are optional preferences.

Migrate existing connections additively. Retain IDs, encrypted credential material, and notebook references as preferences. Backfill account identity on re-verification. If multiple saved connections resolve to the same Kaggle identity, ask the owner which credential to retain before consolidation. Preserve the previous read-only path through the migration. New runs should reference the connection ID and immutable submission data, never the secret.

### Read and write operations

| Stage | Operations |
| --- | --- |
| Account and discovery | Verify identity, list notebooks, inspect notebook/version and operational capabilities |
| Approved execution | Create a private notebook or submit a new version of an owned notebook from an approved source, with an allowed accelerator |
| Tracking and output | Read the exact remote version and status, link logs where supported, enumerate output file metadata, surface W&B references |
| Later, where supported | Remote cancellation and richer event delivery. Advertise operations only after provider credentials and API behavior have been verified in development |

Use a single Core service for each operation and recheck the live Pluxa principal, connection ownership, operation policy, and target on all Console and MCP calls. Start with the Console and expose typed MCP tools such as `kaggle_list_notebooks`, `kaggle_prepare_run`, and `kaggle_get_run` after authorization tests. Return opaque IDs and bounded metadata. Any tool-driven write requires a short-lived, single-use Core approval bound to the actor, connection, target, revision, operation and accelerator. Issue approval through an authenticated Console action and consume it atomically with the run record. Keep **Kaggle Template** under administrator settings for any existing static installations.

### Submit and reconcile

1. Resolve the approved source to an immutable Git commit or uploaded artifact digest. Start with an approved Git repository and path. Fetch only that source under a bounded server-controlled process. Validate notebook paths, sizes, and metadata. Do not execute notebook code in Oracle or accept shell arguments from callers.
2. Show the account, exact target, source revision, and accelerator before recording approval. Creating a notebook defaults to private. A write to an existing notebook must confirm ownership and target. Source content and metadata may have different authors, so enforce the configured egress rules independently.
3. Persist the normalized request, request hash, and idempotency key per user. Use the existing run/event transaction and lease. Serialize writes to the same remote notebook across account connections where practical. Select accelerators through an allowlist with account/quota limits; report Kaggle rejection without silently falling back.
4. Dispatch from the private adapter through the official Kaggle client. Kaggle's supported push operation creates a version and normally starts a run. Capture the remote owner, slug, and immutable version or other API-provided run identifier that can be verified. Poll that identifier, never the latest version by default. An ambiguous push goes to reconciliation. If Core cannot prove what happened, show `unknown` and require operator review before another push. Avoid automatic retries of ambiguous writes.
5. Write state transitions to `run_events`. Show the result under **Jobs → Runs**. Cancel queued work in Core. Hide live cancellation until a supported remote cancellation operation and its result semantics are proven.
6. If configured, the notebook publishes artifacts to the user's private W&B project using its Kaggle-side secret. Bind that publication to the Pluxa run ID and record the verified W&B project, run ID, exact artifact version or digest, and link. Keep the Kaggle execution result independent of W&B publication. A missing or failed publication gets its own state without re-running the notebook.

### Isolation

Use the existing owner-scoped encryption for Kaggle credentials and version the credential encryption key for rotation. Core resolves credentials only inside the provider call and sends them over the private adapter channel with separate service authentication. Never send them to MCP clients, generic extension endpoints, executions, or logs. In the adapter, isolate temporary storage, use argument vectors and a fixed executable, bound concurrency and timeouts, and restrict network destinations. Disable scheduled jobs on disconnected credentials and report already-dispatched runs according to what Kaggle can still confirm.

## Delivery order and acceptance

| Increment | Acceptance on development |
| --- | --- |
| 1. Account-scoped discovery | Two Pluxa users and multiple Kaggle accounts. One connection can list and select at least two owned notebooks. A shared notebook works by authorized reference. Other users cannot list or verify someone else's account. Existing connections migrate without losing access or requiring re-entry of all tokens. |
| 2. One safe run | Submit one approved private notebook from an immutable source with CPU, followed by one supported GPU where quota permits. The queue survives a Hub restart, two idempotent submissions produce one run, and a timeout after submit never triggers an automatic duplicate. |
| 3. MCP and output | Console and MCP return the same owner-scoped run. A tool call cannot bypass approval or reuse approval for a changed GPU. A completed run links one verified W&B artifact version. W&B failure preserves Kaggle completion and exposes publication status. |

Use simulated upstream responses in CI for auth errors, permission denial, rate limits, retry/reconciliation, and cross-user isolation. Use the real Kaggle development smoke test for account pagination, version correlation, accelerator acceptance, and exact artifact linking. Enable discovery first and gate writes separately. Rollback disables writes and leaves credentials and run history intact. Production rollout follows the normal review gate.

## References

- [Existing Pluxa orchestration architecture](orchestration.md)
- [Existing Kaggle adapter and account setup](../extensions/kaggle/README.md)
- [Official Kaggle notebook commands](https://github.com/Kaggle/kaggle-cli/blob/main/docs/kernels.md)
- [W&B Artifacts](https://docs.coreweave.com/products/wandb/artifacts)
