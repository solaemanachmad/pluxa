# Pluxa Core Phase 2 checkpoint

The execution branch is `feat/pluxa-core-execution`, based on Phase 1 commit `64c9a6d` and the terminal-records commit `3c06e9d`. Use `git log -1 --oneline` to identify the checkpoint revision. Development currently runs `3c06e9d`. Changes on this branch require a separate development rollout.

## Implemented contracts

| Surface | Behavior |
| --- | --- |
| Console terminal | An authenticated operator may run one command at a time per account and Full-mode device. PostgreSQL records status and exit code. Command text and output are excluded from the records. |
| Device Jobs | `GET /api/jobs` lists the operator's last 50 inspection jobs. `POST /api/jobs` accepts a device ID and an idempotency key. The same key and device return the same record. `POST /api/jobs/:id/cancel` cancels queued jobs owned by that account. |
| Job worker | PostgreSQL claims queued inspections with row locks and a 30-second lease. Each hub worker holds at most one active inspection. Each account has at most 16 queued or running jobs. The worker sends the existing read-only `info` operation with a 10-second deadline. |
| Recovery | Queued records survive a hub restart. Expired claims become interrupted and are never automatically dispatched again. Results are stored only for the running claim inside its lease. |
| MCP | `devices` exposes permitted tool names. `tools/list` filters tools by the device access mode. `jobs_status` lists recent inspection jobs under the authenticated account. |
| File transfer | The hub hashes source bytes with SHA-256. Updated destination agents validate before writing and acknowledge the digest. Unix agents finalize with a temporary sibling file and a scoped rename. Windows overwrites use the existing opened file to preserve its ACL. A legacy destination is reported as unverified. |
| Desktop | Windows agents enumerate visible, titled top-level windows and can request native foreground focus by window handle and process ID. The console exposes these tools in the Screen view. Windows controls foreground permissions. |

## Platform verification

| Platform | Status |
| --- | --- |
| Linux aarch64 sandbox | Authorized environment for Rust tests and disposable PostgreSQL integration. Native desktop tools are excluded from advertised capabilities. |
| Windows x86-64 | The workspace passed cargo check for x86_64-pc-windows-msvc against the target SDK. Native runtime acceptance requires a separate authorized desktop VM. The existing working PC is excluded. |
| macOS | No authorized runtime. Native desktop capability is unavailable. |

## Verification recorded in this checkpoint

The web production build, locked Rust tests, and Linux/PostgreSQL integration passed for Phase 2, including pairing, OAuth PKCE, filesystem isolation, integrity rejection, terminal history, and device job idempotency and cancellation. Windows target checking passed. npm and RustSec reported no known vulnerabilities. RustSec retained the existing unmaintained `chrono` and yanked `pin-project-lite` warnings.

The Phase 1 baseline commit passed its published Ubuntu, Windows, web, and integration CI before this branch. Cross-platform desktop runtime and real browser acceptance remain open.

## Security and recovery

The primary boundaries are operator identity, registry device ownership, device access mode, explicit native OS permissions, and filesystem capabilities. OAuth access tokens may read job status through MCP and cannot submit or cancel from the console. Inspection workers never execute user-provided commands. The worker preserves uncertainty when a lease expires. Running inspection cancellation and automatic retries remain disabled. Legacy agents can transfer files without checksum acknowledgement, and the transfer result identifies this case.

During rollback, retain the database and switch the application image back to the last validated commit. The device-job tables and indexes are additive. To reproduce local integration, build the web bundle, run `cargo test --workspace --locked` and `cargo build --workspace --locked`, then point `DATABASE_URL` at a fresh disposable PostgreSQL database and run `python3 tests/phase1_smoke.py`.

## Acceptance gaps and exact next steps

1. Add a versioned terminal session protocol with an explicit Full-mode capability, bounded output cursors, attach authorization and process-tree cleanup. Implement and verify Linux PTY lifecycle in the sandbox before implementing ConPTY.
2. Obtain a disposable authorized Windows desktop for live Win32 and ConPTY tests. Add semantic accessibility, window capture, display selection, DPI handling, and explicit clipboard permissions. Linux and macOS native desktop adapters require their own authorized desktop environments.
3. Extend the inspection job contract with priority, running cancellation, explicit retry rules, retention, structured progress, and artifact references. Add an integration test that interrupts the worker during an active lease and verifies no duplicate dispatch after restart.
4. Add transfer sessions, resumable chunks, quotas, temporary-file reconciliation, and retryable artifact finalization. Verify transfer interruption across process restarts.
5. Complete real browser acceptance for the new console, privilege and tenant isolation coverage, and actual ChatGPT and Claude connector verification on development.
