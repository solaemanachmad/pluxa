# Pluxa Core Phase 2 checkpoint

The execution branch is `feat/pluxa-core-execution`, based on Phase 1 commit `64c9a6d` and the terminal-records commit `3c06e9d`. Use `git log -1 --oneline` to identify the checkpoint revision. Development currently runs `3c06e9d`. Changes on this branch require a separate development rollout.

## Implemented contracts

| Surface | Behavior |
| --- | --- |
| Console terminal | An authenticated operator may run one command at a time per account and Full-mode device. PostgreSQL records status and exit code. Command text and output are excluded from the records. |
| Interactive PTY | A Full-mode agent may opt in with `PLUXA_ENABLE_PTY=1`. An authenticated xterm.js console opens and attaches to PostgreSQL-backed session IDs. The agent returns cursor-based bounded output and accepts input, resize, and close operations. Linux uses a systemd user service and cgroup. Windows uses ConPTY and a Job Object. The Windows helper starts its shell only after assignment to the job. |
| Device Jobs | `GET /api/jobs` lists the operator's last 50 inspection jobs. `POST /api/jobs` accepts a device ID, idempotency key, priority from -2 to 2, and optional start delay from 0 to 300 seconds. Reusing a key requires identical parameters. `POST /api/jobs/:id/cancel` cancels queued inspections or requests cancellation of a running inspection owned by that account. |
| Job worker | PostgreSQL claims eligible inspections by priority with row locks and a 30-second lease. Each hub worker holds at most one active inspection. Each account has at most 16 queued or running jobs. The worker sends the existing read-only `info` operation with a 10-second deadline. |
| Recovery | Queued records survive a hub restart. Expired claims and uncertain transport outcomes become interrupted. Explicit agent failures can retry twice with backoff. On running cancellation the worker discards the result. Terminal jobs expire after 30 days when no artifact still references them. |
| MCP | `devices` exposes permitted tool names. `tools/list` filters tools by the device access mode. `jobs_status` lists recent inspection jobs under the authenticated account. |
| File transfer | The hub hashes source bytes with SHA-256. Updated destination agents validate before writing and acknowledge the digest. Unix agents finalize with a temporary sibling file and a scoped rename. Windows overwrites use the existing opened file to preserve its ACL. A legacy destination is reported as unverified. |
| Desktop | Windows agents enumerate visible titled windows and request native focus. Linux X11 agents enumerate, focus, and capture visible windows using an authenticated local display. The console checks advertised capabilities. Wayland and headless Linux do not advertise desktop tools. |
| Resumable artifacts | Authenticated uploads reserve up to 25 MiB per file and 100 MiB or 32 records per account. PostgreSQL persists 1 MiB chunks. A retry must match the stored bytes at that offset. Completion checks SHA-256, then makes the object downloadable. An artifact can reference an inspection job owned by the same account. MCP lists completed artifact metadata. The Console job row opens an artifact panel filtered to that job, where uploading, resuming, and downloading use the existing integrity checks. |

## Platform verification

| Platform | Status |
| --- | --- |
| Linux aarch64 sandbox | Authorized environment for Rust tests and disposable PostgreSQL integration. Headless agents exclude desktop tools. The Xvfb fixture tests native X11 focus, authorized window capture, and Workspace-mode denial through MCP. |
| Windows x86-64 | The authorized working-pc passed native Win32 enumeration and focus, ConPTY input/output and resize, and Job Object process-tree cleanup for normal closure, agent replacement, and device revocation. |
| macOS | No authorized runtime. Native desktop capability is unavailable. |

## Verification recorded in this checkpoint

The web production build, locked Rust tests, and Linux/PostgreSQL integration passed for Phase 2, including pairing, OAuth PKCE, filesystem isolation, integrity rejection, terminal history, and device job idempotency and cancellation. Windows target checking passed. npm and RustSec reported no known vulnerabilities. RustSec retained the existing unmaintained `chrono` and yanked `pin-project-lite` warnings.

The Phase 1 baseline commit passed its published Ubuntu, Windows, web, and integration CI before this branch. Cross-platform desktop runtime and real browser acceptance remain open.

## Security and recovery

The primary boundaries are operator identity, registry device ownership, device access mode, explicit native OS permissions, and filesystem capabilities. OAuth access tokens may read job status through MCP and cannot submit or cancel from the console. Inspection workers never execute user-provided commands. The worker preserves uncertainty when a lease expires. Authentication and device policy are checked at dispatch. Legacy agents can transfer files without checksum acknowledgement, and the transfer result identifies this case.

During rollback, retain the database and switch the application image back to the last validated commit. The device-job tables and indexes are additive. To reproduce local integration, build the web bundle, run `cargo test --workspace --locked` and `cargo build --workspace --locked`, then point `DATABASE_URL` at a fresh disposable PostgreSQL database and run `python3 tests/phase1_smoke.py`.

## Acceptance gaps and exact next steps

1. ~~Add an acknowledged stop protocol for devices that disconnect immediately before revocation.~~ Implemented: both online replacements/revocations and offline-reconnecting revoked devices exchange `AgentStop` / `AgentStopAck` and persist `stop_acked_at` in PostgreSQL.
2. Add semantic accessibility, window capture, display selection, DPI handling, and additional native platform adapters. Linux X11 uses a disposable virtual display. Wayland and macOS adapters still need authorized test environments.
3. ~~Extend the inspection job contract with structured progress and long-running execution.~~ Implemented: `device_jobs` tracks `kind` (`inspect` / `deep`), `progress` (0–100), and `stage`, renews the 30-second lease via a 10-second heartbeat during long-running calls, and honours mid-flight cancellation. The existing integration test interrupts the hub during an active lease and verifies that the job reaches the interrupted state without a new dispatch.
4. ~~Extend verified resumable hub artifacts to direct agent-to-agent chunk sessions. Add scheduled retention policy controls and verify interruption on agent restart.~~ Implemented: `POST /api/artifacts/transfer` streams SHA-256 verified chunks between agents, marks active transfers `interrupted` if the source agent restarts or disconnects, and `POST /api/artifacts/:id/retention` + `PLUXA_RETENTION_INTERVAL` control artifact retention.
5. Complete real browser acceptance for the new console, privilege and tenant isolation coverage, and actual ChatGPT and Claude connector verification on development.

## Artifact and X11 test notes

Use `POST /api/artifacts` with `name`, `size`, `sha256`, and optional `job_id`. Send sequential raw chunks with `PUT /api/artifacts/:id/chunks/:offset` and finalize with `POST /api/artifacts/:id/finalize`. List metadata with GET on the collection and read finalized chunks at the same offsets. Incomplete uploads expire after 24 hours and finalized uploads expire seven days after verification. Cleanup deletes expired rows and their dependent chunks. Keep the PostgreSQL volume and backups within the development trust boundary.

For X11 QA, with a disposable PostgreSQL database and the web bundle and binaries built, run `xvfb-run -a -s "-screen 0 800x600x24 -nolisten tcp" sh tests/with_x11.sh`. The fixture starts an X11 client, then verifies listing, native focus, capture, and access denial. Linux uses x11rb under MIT OR Apache-2.0. The adapter does not synthesize pointer or keyboard input.

## Windows clipboard permissions

Both clipboard permissions are disabled by default. Set `PLUXA_CLIPBOARD_READ=1` or `PLUXA_CLIPBOARD_WRITE=1` in the Windows agent process environment and restart the agent to grant that operation. The agent advertises the permitted operations only in Full mode. The Hub blocks clipboard calls to older agents that lack the opt-in capability marker. The Console exposes the permitted actions on the Screen tab and reads or replaces remote clipboard text on explicit action. The same `clip` MCP tool reads when `text` is omitted and writes when `text` is supplied. A write rejects embedded nulls, and both directions cap Unicode text at 65,536 UTF-16 code units. Audit records include the tool outcome and omit clipboard content. Windows runtime acceptance is pending.

## Supervised terminal

The Linux agent advertises `pty-systemd-v1` with explicit opt-in and cgroup v2. Windows advertises `pty-conpty-v1` with the same opt-in and refuses to release the shell helper if Job Object assignment fails. Opening also checks that the local systemd user manager is running. There is no unsupervised fallback. Each service caps runtime at 15 minutes, memory at 512 MiB, and tasks at 64. An account has at most eight recent open records and an agent has at most eight in-memory sessions. Closing signals the service control group. A lost input request is not replayed automatically.

The console calls `GET|POST /api/pty/:device/sessions`. The per-session POST accepts `read` with an output cursor, `write` with up to 4 KiB of input, `resize`, and `close`. Reattach uses the same PostgreSQL record and live agent. Hub restart preserves the record while the same agent process is running. Agent restart closes the previous instance’s records when the new instance is observed. On Linux a pidfd monitor in the session service exits when the agent exits, prompting systemd to stop the session cgroup. Windows uses Job Object lifetime for process cleanup. The relay operation is intentionally excluded from generic MCP dispatch. The terminal stores up to 256 KiB of output in agent memory and sends up to 16 KiB per poll.

Run `tests/pty_systemd_smoke.py` on a disposable Linux host with a running, delegated systemd user manager and disposable PostgreSQL, after building the hub and agent. The sandbox namespace rejects cgroup changes. The development VM passed the fixture using a private loopback hub, a dedicated throwaway PostgreSQL container, and a Full-mode disposable agent. The test verified input, bounded output retrieval, resize, cross-account denial, reattach after a hub restart, and cgroup process cleanup. The public development deployment was left on its prior image.

## Native Windows verification

With Python Tk and the `websockets` test package installed in an isolated QA environment, run `python tests/windows_native_smoke.py path/to/agent.exe` and repeat with `--revoke`. The fixture pairs a disposable agent with a loopback WebSocket relay and creates a titled test window. It verifies real Win32 focus, rejects a wrong process ID, and verifies ConPTY IO and cleanup of a background child via an OS process handle. This test does not require credentials for the existing Windows agent. Hub unit tests separately exercise the replacement and revocation notifications and reject a different account's request.
