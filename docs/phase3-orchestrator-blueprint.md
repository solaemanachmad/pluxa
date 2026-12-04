# Pluxa Phase 3 — Operator Console and provider orchestration

Status: proposed design and implementation handoff. Baseline: development commit `0e14abf07231bffeef87a75fd902aec4925fac8a` on `feat/pluxa-integrated-development`. Recheck the branch head and working tree before implementation. Read [Phase 2 checkpoint](phase2-checkpoint.md), [existing orchestration notes](orchestration.md), and [development instructions](development.md). The Phase 2 checkpoint includes historical deployment references.

## Product and feasibility

Pluxa is the control plane for authorized devices and jobs. It owns identity, policy, pairing, approvals, run status, audit, and artifact access. Reuse existing execution systems for their strengths. This design is viable with the existing Hub, PostgreSQL, and Svelte stack. Capacity, provider compatibility, and production readiness still require the acceptance checks below.

The first release should let an operator pair a machine, launch an existing read-only inspection, submit an allowlisted GitHub Actions workflow, observe both from Jobs, and retrieve authorized results. RustDesk and Hermes are separate pilots. Kaggle is an optional Research integration with its own acceptance gate.

## Architecture

```mermaid
flowchart LR
  U[Operator / Svelte Console] --> H[Pluxa Hub]
  M[MCP client] --> H
  H --> P[(PostgreSQL: policy, jobs, events, artifacts)]
  H --> A[Paired Pluxa Agent]
  P --> W[Bounded dispatcher and reconciler]
  W --> G[GitHub Actions API]
  W -. optional .-> E[Private Hermes API]
  W -. optional .-> R[Research adapter]
  R -. optional .-> K[Kaggle]
  U -. native client .-> D[RustDesk signaling and relay]
```

Reuse Hub authentication and device access modes, the existing agent connection, inspection jobs, resumable artifacts, MCP visibility controls, PostgreSQL leasing, and telemetry. Start with a dispatcher task in the existing Hub deployment. Run it independently only when load or fault isolation warrants. Keep provider and device job storage separate where targets and lifecycles differ. Compose a unified read model with stable namespaced IDs and pagination. Preserve existing API responses and terminal/PTY behavior.

| Integration | Use | Boundary and rollout |
| --- | --- | --- |
| GitHub Actions | First external executor, for a controlled workflow in a test repository | GitHub App installation restricted to selected repositories. Grant Actions write only where dispatch or cancellation is needed. Allowlist repository, workflow, ref, and typed inputs. Treat the tracked commit SHA and execution identity as mandatory. [Workflow API](https://docs.github.com/en/rest/actions/workflows) · [Run API](https://docs.github.com/en/rest/actions/workflow-runs) |
| RustDesk | Native interactive remote desktop | Pilot the official client and OSS `hbbs`/`hbbr` on a separate service boundary. Pluxa records the operator's authorized launch intent and shows device mapping. RustDesk authenticates and authorizes its own sessions. Never claim a session connected based on a launch. Keep confirmation enabled in the pilot and verify native-client launch per OS. Review Pro only if centralized controls or SSO become requirements. [Self-hosting](https://rustdesk.com/docs/en/self-host/index.html) |
| Hermes Agent | Optional private worker for bounded language or document tasks | Verify the pinned release's run API, cancellation, and model configuration. Start with one low-risk workflow and a minimal tool profile. Isolate its workspace and credentials. Keep its endpoint private and out of browser code. Add a separate VM when interactive or untrusted workloads require stronger isolation. [Hermes API](https://hermes-agent.nousresearch.com/docs/user-guide/features/api-server) |
| Kaggle / Research | Optional notebook execution and collection through a Research-owned adapter | Use official Kaggle CLI/API and explicit account authorization. Research owns experiment metadata and account allocation. Core stores job identity, provenance and permitted artifact references. Verify submitted version versus collected output and permitted usage. Limit in-flight work per kernel when status is latest-only. Label cancellation unsupported until verified. Leave the Research repository untouched in Phase 3. [Kaggle CLI](https://github.com/Kaggle/kaggle-cli/blob/main/docs/kernels.md) |

Start with PostgreSQL and bounded background work. Revisit Temporal when multi-day dependency graphs, compensation, or scheduling requirements exceed the operational simplicity of PostgreSQL. Collect queue depth, lease expiry, and recovery data before adding infrastructure. No new broker is needed for the first release.

## Orchestration contract

1. **Admission.** Authenticate the operator and resolve policy server-side. Validate the job kind, target, schemas, quota, and any required approval. Persist one request per scoped idempotency key. Accept identical replays and reject changes to the original intent. Keep timestamps, request hash, requester, target, and config revision.
2. **Claim.** Claim eligible work with a short PostgreSQL transaction using the existing lease pattern. Persist intent and attempt identity before external calls. Fence state writes with the lease token and keep provider requests outside transactions. Recheck policy before dispatch, cancellation and artifact publication. Apply independent per-user and per-provider limits.
3. **Dispatch.** Define a versioned typed adapter interface for capabilities, submit, status, optional cancel, and artifact listing. For GitHub Actions, verify the selected workflow runs a pinned commit using a dedicated test workflow. Capture the returned run ID when supported. Pass a unique correlation ID. If a response is ambiguous, reconcile by exact correlation and expected repository/workflow/ref before deciding whether it is safe to retry. Keep unresolved attempts visibly uncertain. Do not match the latest run or automatically replay a possibly accepted launch.
4. **Reconcile.** Poll by stored provider execution ID with bounded backoff and deadlines. Persist an append-only transition trail. Use monotonic transitions and guard duplicate or stale updates. Expose queued, dispatching, running, cancellation requested, completed, failed, cancelled, and interrupted/unknown as distinct outcomes. Confirm external cancellation before reporting cancelled.
5. **Collect.** Record provider run ID, source revision/version, filename, MIME, byte count, checksum, and retention deadline for each imported artifact. Reuse existing owned downloads and quotas. For large results, initially show a provider link that requires the operator's provider authorization. Apply download size caps, archive path checks, and content limits where import is enabled. Redact secrets from diagnostics and retain only bounded logs.

Expose provider jobs through an additive API after inspecting current routes. Keep current MCP jobs visibility and authorization. Any later MCP submission must use the same admission and approval logic as the Console. Provider credentials, raw terminal output, and filesystem paths stay out of status events.

## Frontend

Use the [frontend UI/UX specification](phase3-frontend-ui-ux.md) for layout, iconography, responsive behavior, and acceptance checks.

- **Homepage.** One primary sign-in action, one theme control, and one product screenshot or live preview drawn from the same Console design system.
- **Machines.** Default post-login view. Show name, OS, mode, last seen, and status per device. Reserve global notices for actual service failures. Pairing shows OS instructions, pending device identity and an explicit approval tied to the existing challenge and expiry. Never auto-approve unsolicited requests.
- **Machine detail.** Overview, Jobs and Files. Show a Run inspection action only when the user and device can execute it. Put remote desktop or terminal behind capability and permission checks. Place the RustDesk action here after the pilot.
- **Jobs.** Unified table on desktop and cards on narrow screens, with a detail page for history, progress, cancelled/unknown outcomes, permitted actions, and artifacts. Distinguish unsupported provider functions from temporarily unavailable ones.
- **Navigation.** Machines, Jobs and account menu with logout. Account menu can host the signed-in theme control. Use labelled icons, keyboard navigation, focus states and plain language. Test mobile, tablet and desktop widths, including long names and empty/error states.

## Deployment and operations

Development stays on the existing Oracle environment. GitHub deployment of Pluxa and GitHub workflows executed by Pluxa are different identities and permission sets. Keep privileged deployment credentials outside provider adapters. Run providers with separate accounts, mounts and resource limits. Keep PostgreSQL, Hermes and internal services on private networks. Scope egress to approved provider hosts. Review RustDesk ingress separately with its documented network requirements. Capture queue age, stale leases, provider failures, artifact rejection and request correlation in existing telemetry. Rotate provider credentials independently.

Use additive migrations, migration rehearsal on a copied development database, verified backup, previous-image rollback, and feature flags off by default for optional adapters. Coordinate any database-restoration decision separately from image rollback. Rollout on development is gated by the existing CI workflow. Production release requires separate authorization and operations review.

## Implementation order and acceptance

1. **Console first.** Map existing routes in `crates/hub/src/main.rs` and current components under `web`. Deliver responsive Machines → pairing → inspection → job → artifact on existing APIs. A disposable Windows agent must appear online after approval. Verify expired, rejected and already-used pairing attempts, cross-account denial, logout, keyboard navigation, and mobile layout.
2. **One provider.** Add the bounded GitHub Actions adapter, unified Jobs UI, a fixture repository/workflow and guarded artifact import. Test duplicate submission, timeout after acceptance, Hub restart while running, stale lease, throttling, cancellation race, forbidden target, wrong revision and mismatched artifacts. Verify exactly one external run or a visible unresolved state.
3. **Operations gate.** Run Linux/Windows CI, web build and PostgreSQL integration. Verify public development health, authenticated Console and MCP smoke tests, backup/restore rehearsal, and provider failure with existing device operations still working.
4. **Independent pilots.** Validate RustDesk native session authorization, then Hermes isolation using one bounded task. Consider Research/Kaggle only after approval of the separate interface and handling of versions, quotas, data permissions and results. Each pilot has its own exit decision.

### Handoff for Codex or another engineer

Branch from the latest `feat/pluxa-integrated-development`. Compare the live GitHub source with the historical checkpoint and reuse existing contracts. Implement step 1 as a focused PR, show actual verification results, and include screenshots at mobile, tablet, and desktop sizes. Preserve pairing and mode boundaries, migrations, and public APIs. Keep provider work in separate changes. Keep production, `main`, and Pluxa Research outside this task until separately authorized.
