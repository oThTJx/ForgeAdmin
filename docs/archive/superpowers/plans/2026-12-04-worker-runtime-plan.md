> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Worker Runtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Worker Profile smoke path with a long-lived,
Postgres-backed job consumer that shares the single host binary and shuts down
cleanly.

**Architecture:** The Profile host handles profile resolution, database, and
runtime wiring. `forge-module-worker` contributes job handlers through
`JobHandlerContribution`. The host registers those handlers exactly once, starts
`JobWorker::run_forever` with an idle interval, and joins it on cancellation
without binding HTTP.

**Tech Stack:** Forge Kernel/Jobs/Data-Postgres, Tokio.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

**Depends on:** Plan 0 Final Checkpoint (registry, single host with `--profile` /
`--role`, and `RoleRuntime::shutdown`). The worker is a profile, not a crate.

## Global Constraints

- No HTTP listener.
- No Admin dependency.
- Job handlers come from `JobHandlerContribution`; the host never scans source.
- Graceful shutdown releases leases and shuts down `ModuleApp`.
- Database configuration stays in the Profile host; a missing
  `FORGE_DATABASE_URL` fails before the worker blocks.
- The worker binary is `forge-admin --profile <worker> --role worker`; no
  `apps/worker` crate exists after Plan 0 Final Checkpoint.

## Review Focus

- An empty queue remains resident without busy-looping.
- Cancellation terminates the worker and releases active leases.
- Missing Postgres configuration fails before blocking.
- Contributed handlers are installed exactly once.
- `--role worker` binds no TCP listener even when a port is configured.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Empty queue busy-loops | Med | Idle interval + test asserts bounded claim attempts |
| Shutdown drops active leases | High | `RoleRuntime::shutdown` joins the worker; lease release tested |
| Handler registered twice | Med | Registry built once from the contribution; duplicate test |
| Worker accidentally starts HTTP | High | Role plan test asserts no listener and no `/health` route |
| Missing DB fails late | Med | Config validation before `JobWorker::run_forever` |

## Open Questions

- Should the worker expose a metrics-only listener? Decided: no; process
  metrics are scraped from the host when `--role all` includes HTTP, otherwise
  logs/OTel only.

---

### Task 1: Long-Lived Worker Host

**Files:**
- Modify: `crates/modules/forge-module-worker/src/lib.rs`
- Modify: `apps/forge-admin/server/src/runtime.rs`
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/app.rs` (worker role)
- Keep: `apps/worker/profile.toml` (profile, not a crate)
- Modify: `scripts/smoke-examples.ps1`, `scripts/smoke-examples.sh`
- Test: `crates/modules/forge-module-worker/tests/worker_runtime.rs`,
  `apps/forge-admin/server/tests/worker_role.rs`

**Interfaces:**

```rust
pub struct WorkerHost {
    pub registry: Arc<JobRegistry>,
    pub queue: Arc<dyn JobQueue>,
    pub principal: JobPrincipal,
}

pub async fn build_worker_host(
    registration: forge_kernel::module::ModuleRegistration,
    config: &AppConfig,
) -> Result<WorkerHost, String>;

pub async fn run_worker_host(host: WorkerHost, roles: &mut RoleRuntime) -> Result<(), String>;
```

- `build_worker_host` reads `JobHandlerContribution` from the registration,
  builds `JobRegistry`, and returns the host without spawning.
- `run_worker_host` starts `JobWorker::run_forever(principal, idle)` and stores
  the `(Cancellation, JoinHandle)` in `RoleRuntime` (Plan 0 Task 9). It never
  starts Axum.
- The system principal is `JobPrincipal { permissions: ["*"], .. }`; actor
  validation uses the shared directory.

- [x] **Step 1: Write failing lifecycle tests**

Use a memory queue for cancellation/lease-release mechanics and a conditional
Postgres test for claim/requeue. Assert:
- an idle worker performs no busy loop (bounded claim count in 100 ms);
- cancellation exits and joins the task;
- a missing `FORGE_DATABASE_URL` fails in `build_worker_host`;
- the handler contribution is installed exactly once.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-module-worker --test worker_runtime && cargo test -p forge-admin-server --test worker_role`
Expected: FAIL.

- [x] **Step 3: Implement runtime and shutdown**

Use `RoleRuntime` for the cancellation token and join handle. Do not start Axum.
Do not construct Admin services. Keep the idle interval configurable through
`FORGE_JOB_IDLE_MS` (default 1000).

- [x] **Step 4: Verify**

```text
cargo test -p forge-module-worker
cargo test -p forge-admin-server --test worker_role
powershell -File scripts/smoke-examples.ps1
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/modules/forge-module-worker apps/forge-admin scripts
git commit -m "feat: long-lived worker profile with graceful shutdown"
```

### Final Checkpoint

- [x] `--role worker` stays resident on an empty queue without busy-looping
- [x] Cancellation releases leases and shuts down `ModuleApp` without an HTTP listener
- [x] Missing `FORGE_DATABASE_URL` fails before the worker blocks
- [x] Smoke script exercises the worker **profile**, not a deleted host crate
- [x] Targeted gates green (`forge-module-worker`, `worker_role`); full
      `--all-features` deferred (same Windows all-features cost as Plan 4A)
