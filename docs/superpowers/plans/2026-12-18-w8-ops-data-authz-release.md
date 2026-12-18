# W8 — Observability / secrets / data authorization / release discipline (reconstructed plan)

> **Reconstruction note.** The original file was damaged by the same GBK/UTF-8
> encoding accident as the W6 plan; this is a clean UTF-8 restatement with
> evidence-based status.

**Goal:** make the platform operable and auditable: cross-tenant read model,
audit archiving, secret encryption/rotation, signed webhook delivery with
retries and a dead-letter path, data-authorization enforcement with field
masking, and a repeatable release/migration drill.

**Constraints**

- Platform analytics never read business tables; only projections.
- Secrets are never stored in plaintext; rotation has a bounded dual-read window.
- Webhooks are signed, retries are capped, failures end in a DLQ — never an
  infinite retry.
- Data authorization lives in one policy layer (`data_authz`); business code
  does not scatter scope checks.
- Migrations are forward-only; the frozen baselines are checked in CI.

## Tasks and status

- [x] **W8-1a Read-model planning** — `plan_reads` fails closed when a
      projection is missing; tenant/product consumers read business tables,
      platform analytics reads `PROJECTION_TABLES`.
- [x] **W8-1b Projections** — `forge_read_model_tenant` (migration 0006) and
      `forge_read_model_product` (migration 0009) with idempotent upserts; the
      scheduled projection job refreshes both halves every 10 minutes.
- [x] **W8-2a Audit archive** — `PgAuditLog::archive_before` copies rows in a
      single CTE before deletion; retention window is explicit.
- [x] **W8-2b Webhooks** — HMAC-SHA256 signature over the raw body,
      exponential backoff, capped attempts, DLQ state, in-memory and Postgres
      queues, plus a host HTTP transport and scheduled delivery loop.
      Observability: `forge_domain_failures_total{kind="webhook"}` plus the
      `forge_webhook_deliveries` table.
- [x] **W8-3a AEAD envelope** — AES-256-GCM secret envelope with versioned keys,
      `EnvelopeSecretStore::rotate`, plaintext never stored; environment
      references stay unsealed.
- [x] **W8-3b Persistent ciphertext store** — the integrations platform-secret
      store persists ciphertext in Postgres (survives restart), real-PG tested.
- [x] **W8-4 Data authorization** — tenant predicate first, then row scope
      (All/Dept/DeptAndSub/SelfOnly); sensitive attrs masked in list/create/
      update responses; `DeptAndSub` expands the department subtree; read paths
      answer 404 for out-of-scope ids while writes explain the escalation.
- [x] **W8-5 Release discipline** — `scripts/release-drill.ps1`
      (refuse-default-password → status → apply → verify → idempotent re-apply),
      the `release-drill` CI job, `check-migrations.mjs` plus the standalone
      `scripts/check-baseline-frozen.mjs` freeze gate with its contract test.

## Evidence

- `forge-module-system --lib` and real-PG suites (`read_model_pg`,
  `entitlements_archive_pg`, `scim_pg`, `tenant_lifecycle`)
- `forge-events`, `forge-secret`, `forge-module-integrations` (real PG)
- `forge-admin-server --lib` + `webhook_http`, `rate_limit_http`,
  `admin_spec_coverage`
- Browser smoke: `apps/forge-admin/web/e2e` via Playwright (login shell)

## Residual risks

- Webhook delivery is proven against a local endpoint; a real third-party
  endpoint is not part of the suite.
- Field masking applies to the surfaces that serialize user data today; a new
  serializer must reuse `mask_user_attrs`.
- Secret rotation requires operators to follow the runbook; a lost old key is
  unrecoverable by design.