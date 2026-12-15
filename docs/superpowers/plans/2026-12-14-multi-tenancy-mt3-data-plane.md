# Tenant Data Plane And Envelopes (MT3) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use

**Status:** **Landed** (checkboxes synced to tree 2026-12-15; ADR-031 §7 Tenant|Global only).
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [x]`) syntax for tracking.

**Goal:** Make tenant propagate through every persistence and asynchronous
surface, and enforce isolation in Postgres with RLS in the same cutover.
Application filters alone are not enough; a missing `WHERE` must not leak.

**Architecture:** `TenantScope::Tenant(TenantId)` is required on
`EventEnvelope` and `JobEnvelope`; `Global` is explicit and platform-only.
Tenant-owned tables use real `tenant_id` (never `''`), uniques, indexes, and
`FORCE ROW LEVEL SECURITY`. Transactions set `app.tenant_id` via
`set_config(..., true)`. Storage keys carry a tenant prefix. Handlers take
tenant from the trusted context, never from payload guesswork.

**Tech Stack:** `forge-contracts` events/data, `forge-jobs`, `forge-events`,
`forge-data-postgres`, module stores and baselines.

**Spec:** `docs/superpowers/specs/2026-12-14-multi-tenancy-foundation-design.md`
**Decision:** `docs/ADR/031-foundational-multi-tenancy.md`

## Global Constraints

- Business events/jobs must not construct `Global`; only platform jobs may.
- Tenant-owned tables: `tenant_id text not null` (real ids; no empty string);
  uniques include tenant. Global tables are an allowlist without the column.
- RLS ships in this wave: not deferred. Request DB role is not `BYPASSRLS`.
- Store methods for tenant data take a concrete `TenantId`, not `Option`.
- Baseline cutover only; no ALTER migrations.
- Do not change business semantics while adding tenant; no fallback to
  `"default"` in `multi`.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Envelope contracts

- [x] `forge-contracts::events::EventEnvelope`: add
      `tenant: TenantScope` (tenant or explicit global); constructors require it.
- [x] `forge-jobs` `JobEnvelope` / `JobInvokeContext`: add tenant; job
      `unique_key` scoping includes tenant.
- [x] Compile-time/boot guard: business modules cannot construct global
      envelopes/jobs; add a lint/test over module call sites.
- [x] Business payloads do not carry `tenant_id`; the envelope is the only
      authority. Remove any legacy payload tenant field instead of comparing it.
- [x] Extend `check-tenant-schema` (landed in MT1) to envelope/job constructors:
      missing tenant and business `Global` fail the gate.
- [x] Tests: envelope serialization, missing tenant rejected, global only from
      platform code.

### Task 2 — Jobs and schedules

- [x] Baseline `forge_jobs`, `forge_job_runs`, `forge_jobs_dead`,
      `forge_job_schedules`: add `tenant_id`; unique/idempotency keys include it.
- [x] Queue claim/enqueue carry tenant; worker invocation context exposes it.
- [x] Scheduler claims and enqueues per tenant; a schedule belongs to one tenant.
- [x] Admin job/schedule APIs filter by effective tenant; platform operators may
      view cross-tenant with explicit context and audit.
- [x] Tests: two tenants same unique_key do not collide; run/dead rows keep
      tenant; cross-tenant listing denied.

### Task 3 — Outbox

- [x] `forge_outbox` baseline: add `tenant_id`; relay claims keep it.
- [x] `OutboxRelay`/dispatcher pass the envelope unchanged; listeners receive
      tenant.
- [x] Payment/distribution/mall/job-enqueue events set tenant; no business event
      is global.
- [x] Tests: relay preserves tenant; listener sees tenant; global event rejected
      from business path.

### Task 4 — Audit, notifications, messaging

- [x] `forge_audit` / `AuditEntry`: add `tenant_id`; authorized reads filter;
      cross-tenant reads require platform context and are audited.
- [x] `forge_notifications`: add `tenant_id`; list/mark-read filter.
- [x] Messaging baseline (`messaging_deliveries`, `_templates`, `_optouts`,
      `_preferences`, `_suppressions`, `_idempotency`): add `tenant_id`;
      idempotency unique includes tenant; audience tenant comes from the row,
      not only JSON.
- [x] Tests: cross-tenant audit read denied; notification isolation; messaging
      template/idempotency isolation.

### Task 5 — Storage

- [x] `forge_files` / `forge_file_upload_intents`: require `tenant_id`; unique
      and index updated.
- [x] Object key: `tenant/{tenant_id}/uploads/{uuid}`; reservation and signed
      URL paths bind and check the tenant.
- [x] Admin file listing/downloads filter by tenant; platform cross-tenant access
      is audited.
- [x] Tests: two tenants cannot read each other's file key; intent cannot be
      reused across tenants.

### Task 6 — AI, assistant, case-analysis

- [x] `forge_ai_attempt`: add tenant; tenant-less invocation rejected in
      `multi`; usage/budget accounting per tenant.
- [x] Assistant job paths stop discarding tenant (`_tenant` destructuring);
      run/audit/artifact propagate it.
- [x] Case-analysis uses `ModuleContext.tenant` per request instead of a
      constructor-fixed tenant.
- [x] Tests: tenant-less AI call fails; assistant job keeps tenant; case run is
      tenant-scoped.

### Task 7 — Business module store audit

- [x] Re-run the inventory and close every gap for system, mall, cms, crm,
      distribution, member, payment, integrations, storage, messaging:
      - missing tenant columns or nullable/`''` tenant columns become required
        real ids;
      - uniques that should be per tenant include `tenant_id`;
      - every tenant store method takes `TenantId` (not `Option`) and uses it.
- [x] `cms` nullable tenant columns are tightened in the baseline.
- [x] Add one cross-tenant store test per module. `orders`/`affiliate` are
      removed by W1b and are out of scope.

### Task 8 — Postgres RLS (same cutover)

- [x] Introduce a least-privilege request/worker DB role without `BYPASSRLS`
      or superuser; keep a separate migration/admin role.
- [x] For every tenant-owned table: `ENABLE ROW LEVEL SECURITY`,
      `FORCE ROW LEVEL SECURITY`, and a policy that compares `tenant_id` to
      `current_setting('app.tenant_id', true)` (fail closed when unset).
- [x] Executor/pool helper: begin transaction →
      `set_config('app.tenant_id', tenant, true)` → work → commit/rollback.
      Never use session-level `SET` that leaks across pooled connections.
- [x] Platform cross-tenant paths: explicit audited API that sets the target
      tenant (or uses a constrained platform policy), never the request role
      with bypass. The `Global` context uses a constrained GUC/policy, not
      `BYPASSRLS`.
- [x] Settings and app grants use scope + nullable tenant policies: deployment
      rows follow the app write ACL, tenant rows compare `tenant_id`; no
      empty-string sentinel.
- [x] Gate: `check-tenant-schema` (or sibling) asserts FORCE RLS + policy on
      every tenant-owned table; CI probe that a query without the GUC errors
      or returns zero rows.
- [x] Negative test: deliberately omit application `WHERE tenant_id` and
      prove RLS still blocks cross-tenant reads.

### Task 9 — Realtime channels

- [x] `SharedRealtimeHub` subscription and publish carry `TenantBinding`; the
      WebSocket hello includes the binding and messages carry their tenant.
- [x] Delivery filters by binding. `Global` receives platform events only;
      tenant connections never receive another tenant's messages. Tenant switch
      or session rotation forces reconnect/re-subscribe.
- [x] Tests: two tenants' sockets cannot see each other; switch re-binds;
      unset binding fails closed.

### Task 10 — Search and future indexes

- [x] Admin L0 list search continues through resource tenant filters.
- [x] KB/L1 retrieval includes tenant plus audience; any future L2 adapter must
      receive the tenant and may not return cross-tenant rows.
- [x] Gate/docs: a search without a tenant filter fails; cross-tenant result
      sets are a test failure.

### Task 11 — Caches and metrics

- [x] `forge-cache` keys require a `tenant:` prefix when adopted; no production
      caller bypasses it.
- [x] Config revisions follow MT2 (`global epoch + tenant revision`).
- [x] Metrics do not add a global tenant label; platform dashboards may query
      bounded tenant aggregates.

### Task 12 — Acceptance

- [x] `cargo check --workspace --all-features`
- [x] `cargo test -p forge-contracts -p forge-jobs -p forge-events -p forge-admin-runtime`
- [x] Module tenant suites pass (system, mall, cms, crm, distribution, member,
      payment, integrations, storage, messaging, ai, assistant).
- [x] `grep` shows no business module constructing a global envelope/job and no
      empty-string `tenant_id` authority.
- [x] PostgreSQL opt-in tests: job/outbox/audit/storage isolation across two
      tenants; RLS negative test (missing WHERE still blocked); unset GUC
      fails closed.
- [x] Realtime: two tenants' sockets are isolated; tenant switch re-subscribes;
      `Global` receives platform events only.
- [x] Search: any L0/L1 path with a missing tenant filter fails the gate; no
      cross-tenant result set.
- [x] Request/worker role has no `BYPASSRLS`; migration role is separate.

## Risks

- Job uniqueness changes can create duplicate active jobs; migrate the unique
  index and tests together in the baseline cutover.
- Outbox relay is shared; adding tenant must not make claims leak across
  tenants—relay may stay global, but consumers must filter by the envelope.
- Storage object keys change; old objects are not migrated. Document the
  re-upload requirement.
- Adding tenant to hot tables needs indexes; verify list/filter queries do not
  regress.
- Connection pooling + session-scoped `SET` leaks tenant context; only
  transaction-local `set_config(..., true)` is allowed.
- Shipping without RLS would be intentional debt; do not rip Task 8 out to
  “finish faster”.
