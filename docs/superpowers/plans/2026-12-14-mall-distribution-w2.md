# Mall / Distribution Contract Flip (W2) Implementation Plan

> **Superseded naming / status:** Implemented. “distribution plugin” means
> **Hosted** module `forge.module.distribution`
> ([ADR-030](../../ADR/030-module-kind-and-app-scope.md)).

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove every compile-time and call-time dependency from the mall
application to the distribution Hosted module. Mall publishes paid/refunded facts into
the transactional outbox; distribution consumes them in its own job. A
distribution failure stays in distribution's ledger and never fails a
settlement.

**Architecture:** Mall owns the order state and stages `commerce.order.settled`
and `commerce.order.refunded` v1 envelopes inside the same Postgres transaction
that mutates the order. The outbox relay claims and publishes them. A
feature-gated host listener enqueues `distribution.accrue_order` /
`distribution.reverse_order` jobs; distribution registers the handlers through
`JobHandlerContribution`. The host is the composition root and may know both
sides; mall must not.

**Tech Stack:** `forge-module-mall-api` (new), `forge-contracts` outbox,
`forge-data-postgres` outbox, `forge-events` relay, `forge-jobs`,
`forge-module-distribution`, `forge-admin-server` listeners.

**Spec:** `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md`
**Decision:** `docs/ADR/030-module-kind-and-app-scope.md` §2
**Depends on:** W1a and MT3 (the envelope/job tenant is the authority; W2 does
not carry a second tenant field in business payloads).

## Global Constraints

- Mall must not depend on `forge-module-distribution` or
  `forge-module-distribution-api` after this wave. The host and distribution may
  depend on `forge-module-mall-api`.
- The paid transition emits exactly once: stage the event inside
  `mark_paid`'s transaction, not in payment or route handlers.
- Distribution accrual is idempotent per source event; retries and relay
  redelivery must not double-credit.
- A distribution failure must not change the settlement outcome. Settlement job
  success depends only on the mall order transition.
- No dual path: the synchronous `with_distribution` call and the member-route
  accrual/refund calls are deleted, not gated.
- Tenant is carried by the MT3 envelope/job context. Do not add `tenant_id` to
  business payloads or read a caller-supplied tenant.
- The relay runs only when the process plan has workers
  (`runtime.rs` `start_outbox_relay`); document that deployments without a
  worker do not accrue commission.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Mall contract crate

- [x] Add `crates/modules/forge-module-mall-api/` (workspace member,
      `forge-module-mall-api`).
- [x] Payloads and constants:
      - `commerce.order.settled` v1: `order_id`, `buyer_id`, `paid_cents`,
        `currency`, `source = "mall"`,
        `lines: [{ product_id, sku_id, quantity, line_paid_cents }]`.
      - `commerce.order.refunded` v1: `order_id`, `buyer_id`,
        `refund_cents`, `currency`, `source = "mall"`.
      - `MODULE_ID`, topic constants, serde types, `contract_version`.
      - No tenant field: the envelope (MT3) is the tenant authority.
- [x] `modules.toml`: set `api = "forge-module-mall-api"` on the mall row;
      update `contract_version` if needed.
- [x] `forge-module-mall` depends on `forge-module-mall-api`;
      `forge-module-distribution` depends on it (plugin to host contract is
      allowed).

### Task 2 — Shared outbox SQL helper

- [x] Payment already inserts outbox rows with a raw helper
      (`forge-module-payment/src/store/postgres/mod.rs`,
      `insert_outbox_event`). Hoist the helper into `forge-data-postgres`
      (public `append_event_sqlx(conn, &EventEnvelope)`) and reuse it from
      payment and mall; do not duplicate the SQL.
- [x] The helper uses `INSERT ... ON CONFLICT (id) DO NOTHING` so retries are
      idempotent.

### Task 3 — Mall emits events

- [x] `commerce/pg/ordering.rs` `mark_paid`: after the order, payment, ledger
      and mall-local event writes and before `commit`, stage the settled
      `EventEnvelope` with the shared helper. Build lines from the order items
      already loaded in the transaction.
- [x] The approved refund transition (`commerce/pg/aftersale.rs`
      `decide_refund`, the transaction that moves money and writes the refund
      state) stages `commerce.order.refunded`. The member refund route and the
      Admin refund decision must both reach this transition; there is no second
      emission point.
- [x] Memory store (`commerce/memory/ordering.rs`): record the same envelopes in
      a memory outbox so unit tests can assert emission without Postgres.
- [x] Tests: settling an order stages exactly one settled event with the correct
      tenant, buyer and amount; a duplicate settle stages nothing; refund stages
      one refunded event.

### Task 4 — Seams and descriptors

- [x] Mall descriptor: replace `provides("commerce")` with
      `provides("commerce.order_settled")` and
      `provides("commerce.order_refunded")`.
- [x] Distribution descriptor: `requires` both seams and
      `optionally_depends_on(forge.module.mall)`; keep `hosts = [mall]`.
      Host absence still fails by R2/R3, not by auto-enable.
- [x] Bump distribution `contract_version` and the mall-api version; update
      `modules.toml`.
- [x] Compose preflight test: distribution enabled with mall passes; without
      mall fails with the seam/ host error.

### Task 5 — Distribution consumer jobs

- [x] Add job name constants and payload schema to
      `forge-module-distribution-api`: `distribution.accrue_order`,
      `distribution.reverse_order`.
- [x] Distribution `contribute()` returns a `JobHandlerContribution` for both;
      handlers parse the mall-api payload, read tenant from the job context
      (MT3), and call the existing accrual (`on_paid`) and reversal paths.
- [x] Idempotency: dedupe by source event id (job `unique_key` +
      `(tenant_id, source_module, source_id)` uniqueness in
      `distribution_accrual`; add the constraint if absent).
- [x] Failures return a job error so the job retries and eventually
      dead-letters; nothing is written to the order or payment tables.

### Task 6 — Host listener and relay

- [x] `apps/forge-admin/server/src/listeners/mod.rs`: under
      `#[cfg(feature = "module-distribution")]`, subscribe the two topics and
      enqueue the distribution jobs with `unique_key = <topic>:<event id>` and
      the event payload.
- [x] Keep the existing tracing subscriptions; do not replace them.
- [x] `wiring/outbox.rs` already registers listeners and the appender; verify
      the new subscriptions are installed after migration and module start.
- [x] Document relay/worker behavior in `docs/CONFIGURATION.md` and
      `docs/COMMERCE.md`.

### Task 7 — Delete the synchronous path

- [x] `forge-module-mall/src/payment_bridge.rs`: remove the `distribution`
      field, `with_distribution`, both `on_paid` calls, the
      `distribution accrual failed` error mapping, and the mall-api import.
- [x] `forge-module-mall/src/routes/mod.rs`: remove the distribution field and
      the accrual/refund-reversal calls in the member routes.
- [x] `forge-module-mall/src/lib.rs`: remove the
      `MemberDistributionService as MallDistributionService` re-export and the
      constructor parameter.
- [x] `apps/forge-admin/server/src/host.rs`: remove the
      `with_distribution(...)` block and the distribution feature branch around
      the mall settlement sink.
- [x] `forge-module-mall/Cargo.toml`: remove `forge-module-distribution-api`.
- [x] `grep -rn "forge_module_distribution" crates/modules/forge-module-mall`
      returns nothing.

### Task 8 — Gates and docs

- [x] `scripts/check-dep-edges.ps1`: now enable the full R4 ban: an App crate
      may not depend on a Plugin crate or its `-api` crate. This is the wave
      where the rule can pass.
- [x] Update `docs/DISTRIBUTION.md`, `docs/COMMERCE.md`, `docs/ADR/027-*` and
      `docs/CONFIGURATION.md` with the outbox/job flow and the worker
      requirement.
- [x] Record the removed `MallDistributionService` surface in
      `CHANGELOG.md` / `docs/UPGRADING.md`.

### Task 9 — Acceptance

- [x] `cargo check --workspace --all-features`
- [x] `cargo test -p forge-module-mall -p forge-module-distribution -p forge-admin-server`
- [x] Memory test: settlement succeeds with no distribution; a subsequent
      accrual job credits once; a forced accrual error leaves the order paid and
      no commission row.
- [x] Refund test: an approved full and partial refund stages exactly one
      refunded event and the job reverses the matching commission once; a
      rejected refund stages nothing.
- [x] PostgreSQL opt-in test: relay delivers the settled event; the accrual job
      is idempotent under redelivery.
- [x] `powershell -File scripts/check-dep-edges.ps1`
- [x] Profile with `module-mall` but without `module-distribution` boots and
      settles orders; distribution stays off.
- [x] `grep -rn "distribution" crates/modules/forge-module-mall/src` returns
      only generic words, no crate/type reference.

## Risks

- `mark_paid` is also called from manual Admin flows; emitting inside the
  transaction covers every path, but any path that flips status without
  `mark_paid` must be found and routed through it.
- Order lines must be read inside the same transaction; do not re-query after
  commit.
- Relay disabled means no accrual. This is a deployment fact, not a silent
  fallback; surface it in docs and startup logs.
- Distribution job payloads are versioned by topic; a v2 payload requires a new
  envelope version, not an in-place field change.
