> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Runtime Completeness Master Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Sequence the approved runtime-completeness work into independently reviewable deliverables while preserving Forge's Kernel/Contracts/Runtime/Adapter ownership boundaries.

**Architecture:** Each child plan adds one optional platform capability or one application-level convention. Validation lands before transactional writes because it changes the same Admin write path; application-layout extraction lands last so it does not churn code during interface changes.

**Tech Stack:** Rust 1.85, Axum 0.8, SQLx/Postgres, Redis, AWS SDK for S3, Tokio, serde, tracing, pnpm/Vite shell checks.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- `forge-contracts` remains I/O-free and owns versioned DTOs and stable ports.
- Runtime crates implement behavior; adapter crates own upstream SDK types.
- Only `apps/forge-admin/server` assembles modules, extensions, providers, and process roles.
- Core capability modules remain limited to `system`, `task`, and `storage`.
- Business extensions stay under `apps/<host>/extensions/`.
- Postgres remains the product source of truth.
- Redis remains optional and must not become authoritative application data.
- Existing host migrations `1..11`, and optional extension migrations `100..101`, are frozen.
- WSS uses TLS termination at a reverse proxy/load balancer; Forge provides the WebSocket upgrade.
- No general-purpose ORM, second HTTP framework, second router, or second migration system.
- Every task runs its named test before implementation and again after implementation.
- Do not modify or commit unrelated dirty-worktree changes.

## Review Focus

- A field validation error opens a transaction or reaches the provider before failing.
- A reverse URL silently accepts duplicate route names or missing parameters.
- A cache adapter leaks backend errors as cache misses or becomes auth authority.
- Business data commits while audit or outbox append fails.
- A WebSocket bypasses Origin/auth checks or blocks graceful shutdown.
- An S3 URL is labeled presigned without containing an SDK signature.
- A seeder runs twice across two hosts or records success after partial failure.

Each child plan adds the owning test named in its Review Focus section; this master plan
tracks the cross-plan order.

---

## Child Plans

| Order | Plan | Deliverable | Depends on |
|---:|---|---|---|
| 0 | [Host Harness](2026-12-02-forge-runtime-00-host-harness.md) | Library-backed host build/test entry | None |
| 1 | [Admin Validation](2026-12-02-forge-runtime-01-admin-validation.md) | Typed field enforcement and structured errors | None |
| 2 | [URL Generation](2026-12-02-forge-runtime-02-url-generation.md) | Named routes and reverse URLs | None |
| 3 | [Cache](2026-12-02-forge-runtime-03-cache.md) | Generic cache contracts, memory store, Redis adapter | None |
| 4 | [Transactional Events](2026-12-02-forge-runtime-04-transactional-events.md) | Object-safe UoW, atomic audit/outbox, relay | Host Harness, Admin Validation |
| 5 | [Realtime Transport](2026-12-02-forge-runtime-05-realtime.md) | SSE and WebSocket/WSS upgrade | Host Harness, URL Generation |
| 6 | [Storage And S3](2026-12-02-forge-runtime-06-storage-s3.md) | Shared object storage path and signed S3 URLs | Host Harness, Transactional Events |
| 7 | [Seeding](2026-12-02-forge-runtime-07-seeding.md) | Named ordered seeders with ledger | Host Harness, Admin Validation |
| 8 | [Application Layout](2026-12-02-forge-runtime-08-application-layout.md) | Laravel-Rust-inspired app conventions and host extraction | Plans 0-7 |

## Cross-Plan Merge Order

- [x] **Step 0: Execute the host harness first**

Expose the library-backed assembly and test configuration before any host integration test.
Run `cargo test -p forge-admin-server --test host_harness --test config_isolation`.

- [x] **Step 1: Execute plans 1-3 in separate worktrees**

Run each plan's full verification. A failure in URL or cache does not block validation. Because
the plans touch shared host files, integrate them serially into the target branch.

- [x] **Step 2: Merge transactional events after validation**

Run `cargo test -p forge-admin-runtime -p forge-events -p forge-data-postgres`.
Run the Postgres acceptance test with `FORGE_DATABASE_URL` when available.

- [x] **Step 3: Execute realtime and storage in separate worktrees**

Run their focused tests, then `cargo check -p forge-admin-server`. Resolve shared
`main.rs`/`config.rs`/`Cargo.lock` edits serially.

- [x] **Step 4: Merge seeding**

Run seeder tests and verify repeated startup with the same ledger.

- [x] **Step 5: Apply remaining application layout extraction**

Host entry/assembly was already extracted by the host harness. Do not move remaining files while
an earlier child plan is unmerged. Re-run standards, dependency, frontend, and smoke checks
after extraction.

## Final Acceptance Gate

- [x] **Step 1: Run backend checks**

Run:

```powershell
cargo check -p forge-admin-server
cargo test -p forge-contracts -p forge-web -p forge-web-axum -p forge-admin-runtime
cargo test -p forge-events -p forge-jobs -p forge-cache -p forge-seed
cargo test -p forge-module-storage -p forge-storage
cargo test -p forge-storage-s3 --features live
cargo test -p forge-admin-server
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: every command exits `0`.

- [x] **Step 2: Run frontend and smoke checks**

Run:

```powershell
pnpm lint
pnpm typecheck
pnpm build
node scripts/check-admin-frontends.mjs
```

Expected: every command exits `0`.

- [x] **Step 3: Run extension and realtime acceptance**

Run the existing admin platform smoke plus the SSE/WebSocket tests from the realtime plan.

Expected: Admin CRUD remains functional; streamed and upgraded requests authenticate and
shut down cleanly.

- [x] **Step 4: Record evidence**

Write the command results and any intentional skips to
`docs/superpowers/baselines/2026-12-02-runtime-completeness.md`.

Do not claim completion from source inspection alone.
