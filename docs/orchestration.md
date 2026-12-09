# Pluxa orchestration architecture

Core owns device identity, authorization, capability discovery and execution. Research owns experiments and scientific metadata. Plugins must use versioned APIs and scoped credentials; never bypass device policy. Full mode remains explicit owner opt-in.

## Integration strategy

- Local execution: Tokio, bounded queues, cancellation and durable job records.
- Browser terminal: xterm.js with authenticated session transport.
- Desktop: WebRTC with authenticated signaling; native accessibility adapters and optional OCR.
- Durable workflows: optional Temporal adapter; messaging: optional NATS JetStream adapter.
- Research: optional Ray and MLflow adapters owned by Research, not Core.
- Observability: OpenTelemetry with secret redaction.

Adapters must advertise capabilities, report health, support cancellation where applicable and expose structured errors. Keep the default deployment lightweight. Validate licenses, platform support and resource costs before adopting dependencies.

## Delivery gates

1. CI for Rust and Svelte; fix device identity and execution boundaries.
2. Persistent jobs and terminal with real API-backed frontend.
3. Desktop transport and accessibility adapters.
4. Versioned plugin contracts and Research integration tests.
5. Optional distributed workflow backends and observability.

No adapter is considered implemented until its integration tests pass. Production deployment requires review.

## Phase 2 terminal job records

The device console sends operator-entered commands to `POST /api/terminal/:device/jobs`. The same route with GET returns the signed-in account's 50 most recent records for the device. Full mode and the existing device authorization checks apply when dispatching. A second simultaneous command from the same account to the same device receives HTTP 409.

PostgreSQL stores timestamps, status, and exit code. The command and its output stay out of the job records. An unfinished record becomes interrupted after 90 seconds. The hub never retries a command automatically. The console displays command output for the active request and retrieves job history independently.

The terminal continues to use individual command requests. An interactive PTY, live streams, and remote process cancellation are separate parts of the delivery gate.
