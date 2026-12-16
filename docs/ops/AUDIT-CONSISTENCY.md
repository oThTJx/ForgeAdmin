---
audience: operator
status: active
title: Audit vs write-path consistency
---

# Audit vs write-path consistency

Admin writes go through `AdminRuntime`. Audit is an **obligation**, not a
best-effort log scrape.

## Modes the host can run

| Mode | How | Consistency |
|------|-----|-------------|
| **Same-tx (preferred)** | `AdminRuntime::with_audit` + `with_transaction_factory` | Create/update/delete + audit (+ optional outbox) commit or roll back together via `emit_audit_in` |
| **Best-effort after write** | Audit sink only, no UoW | Provider write commits first; audit append can fail independently — **not** for regulated deployments |
| **RequireAudit fail-closed** | Policy obligation without sink | Runtime refuses the write before side effects |

Forge Admin host wires Postgres audit + `AdminUnitOfWork` (see
`apps/forge-admin/server/src/wiring/admin.rs`). Sample and CI paths should keep
that pairing.

## Author rules

1. Destructive / Mutating Capabilities that declare `require_audit` must run on a
   host that configured both sink and UoW.
2. Custom routes that bypass `AdminRuntime` must either call the same audit sink
   inside the same SQL transaction or document why they are out of scope.
3. Soft-delete / restore / purge already emit audit when using CRUD mount helpers —
   do not add a parallel “activity log” table for the same events.

## Explicitly deferred (ROADMAP)

- Hash-chained audit ledger
- “Audit failure rolls back business write” when audit is remote/async
- Dual-submit CSRF (same-origin Cookie is the current model)

Threat notes: [`docs/security/THREAT-MODEL.md`](../security/THREAT-MODEL.md).
