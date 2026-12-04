# Worker Runtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Worker Profile smoke path with a long-lived
Postgres-backed job consumer.

**Architecture:** The Profile host handles environment and runtime wiring.
`forge-module-worker` contributes job handlers. The host installs those handlers,
starts `JobWorker::run_forever`, and shuts down on cancellation without HTTP.

**Tech Stack:** Forge Kernel/Jobs/Data-Postgres, Tokio.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

**Depends on:** release-readiness plan Task 3 (single host with `--profile` and
`--role`); the worker plan assumes `apps/worker` is a profile, not a crate.

## Global Constraints

- No HTTP listener.
- No Admin dependency.
- Job handlers come from `JobHandlerContribution`.
- Graceful shutdown releases leases and shuts down `ModuleApp`.
- Database configuration stays in the Profile host.

## Review Focus

- An empty queue must remain resident without busy-looping.
- Cancellation must terminate the worker and release active leases.
- Missing Postgres configuration fails before blocking.
- Contributed handlers are installed exactly once.

---

### Task 1: Implement Long-Lived Worker

**Files:**
- Modify: `crates/modules/forge-module-worker/src/lib.rs`
- Modify: `apps/forge-admin/server/src/runtime.rs`, `src/app.rs` (worker role)
- Keep: `apps/worker/profile.toml` (profile, not a crate)
- Modify: `scripts/smoke-examples.ps1`
- Test: `crates/modules/forge-module-worker/tests/worker_runtime.rs`

**Interfaces:**
- The single host runs `--profile apps/worker/profile.toml --role worker` and
  reads `FORGE_DATABASE_URL`.
- No `apps/worker` crate exists after the release-readiness host consolidation.
- Module contributes job definitions/handlers.
- Host registers them into `JobRegistry`.
- Host starts PostgreSQL `JobWorker::run_forever` with an idle interval.

- [ ] **Step 1: Write failing lifecycle tests**

Use a memory queue for cancellation/lease-release mechanics and a conditional
Postgres test for claim/requeue.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-module-worker --test worker_runtime`
Expected: FAIL.

- [ ] **Step 3: Implement runtime and shutdown**

Use Ctrl-C and explicit cancellation. Do not start Axum.

- [ ] **Step 4: Verify**

Run:

```text
cargo test -p forge-module-worker
powershell -File scripts/smoke-examples.ps1
```

Expected: PASS.

