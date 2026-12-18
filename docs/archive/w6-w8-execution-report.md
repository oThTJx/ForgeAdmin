---
audience: developer
status: archived
title: W6–W8 execution report
---

# W6–W8 execution report

> **Historical.** Point-in-time execution report for the W6–W8 programs,
> archived from `docs/ops/`. Not a current authority: the plans it references
> are working documents, and the evidence below is a snapshot of that session.

Evidence-backed status of the three plans:

- [`2026-12-18-w6-control-plane-hardening.md`](../superpowers/plans/2026-12-18-w6-control-plane-hardening.md)
- [`2026-12-18-w7-entitlements-billing-identity.md`](../superpowers/plans/2026-12-18-w7-entitlements-billing-identity.md)
- [`2026-12-18-w8-ops-data-authz-release.md`](../superpowers/plans/2026-12-18-w8-ops-data-authz-release.md)

Every row below is backed by a command in the “Re-running the evidence”
section; nothing is marked done because it “looks finished”.

## Delivered and verified

| Area | What exists | Evidence |
|------|-------------|----------|
| Control-plane hardening (W6) | Host/IP policy, cookie `Domain`, MFA-gated writes, persisted `mfa_verified` (memory + PG), impersonation model/banner, four-eyes approvals, API-key binding | `forge-module-system --lib` 200; `pg_auth_store::postgres_session_keeps_mfa_verification` |
| Permission catalog + roles (W7) | `permission_catalog` (role codes ∩ ceiling), `RoleRecord.permission_codes` dual-write, PG column | system lib, mutation-verified tests |
| Entitlements (W7) | Entitlement snapshot (memory + PG), `project_menus`, migration 0004 | system lib, PG tests |
| Usage/quota/rate (W7) | `forge-admin-runtime::usage` (`UsageSink`, `RateLimiter`, `QuotaGuard`), storage/AI egress wired, host rate limit (`FORGE_ADMIN_RATE_LIMIT_RPM`) | `forge-admin-runtime` tests, `e2e_turn` metadata test |
| Tenant lifecycle + export (W7) | Status machine (`Suspended`, `PendingDeletion`), `POST /admin/tenants/{id}/export`, retention planner (`purge_due`/`purge_plan`) | `tenant_lifecycle` 6 |
| SCIM (W7) | `plan_scim_user`, `jit_decide`, `MfaPolicy`, memory + PG store, `POST /admin/scim/Users`, migration 0007 | system tests, PG tests |
| Read model + archive (W8) | `plan_reads` (fail-closed), `archive_plan`, tenant projection (0006) **and product projection (0009)**, `PgAuditLog::archive_before` (single CTE) | system lib, PG `read_model_pg` 2 |
| Webhooks (W8) | Signing/backoff/DLQ, `WebhookWorker::run_once`, PG queue adapter, host HTTP transport + ticker, durable sealed secrets | `webhook` 3, `webhook_worker` 3, `webhook_pg` 2, `webhook_http` 2 (real TCP) |
| Secret envelope (W8) | AES-256-GCM `EnvelopeSecretStore` with rotation window, PG ciphertext backend, env pass-through | `envelope_store` 4, `platform_secret_store_pg` 2 |
| Data authorization (W8) | `visible_rows` (tenant predicate first), `mask_fields`, `scope_from_attrs`, `membership_visible`, list/read-path enforcement, response masking | `data_authz` 6, list masking route test |
| Release drill (W8) | `scripts/release-drill.ps1` refusing to boot without `FORGE_ADMIN_PASSWORD`, status/up/verify/idempotent-up; JSON evidence under `target/release-drill/` | drill run recorded in the ledger |

## Delivered after the first report

| Item | Evidence |
|------|----------|
| Owner transfer with audit | `POST /admin/tenants/{id}/transfer-owner`; `tenant_owner` 2 tests (single Owner enforced, role moves, audit row, repeat rejected) |
| SCIM bearer-token auth | `FORGE_SCIM_TOKEN`, constant-time compare, session-or-bearer handler; `scim` 3 tests |
| OIDC login | `forge_module_system::oidc` (provider env config, `HttpTokenClient`, exchange/verify, single-use state, 3 tests) + `GET /auth/oidc/callback` (verify → `jit_decide` → SCIM provisioning → session + audit, 2 tests); the host exposes the server bridge on the same policy |
| SAML login | `forge_module_system::saml` (RSA-SHA256 validation, replay guard, shared JIT policy, 5 tests) + `POST /auth/saml/callback` (base64 assertion/signature → session + audit, 2 tests) |
| Federated entry UI | `/auth/login-config` advertises `oidc_enabled`/`saml_enabled`; the login page renders the identity-provider button only when enabled (`GET /auth/oidc/start` redirects); new vitest covers it |
| Tenant archive | `TenantArchive` carries the tenant's tenant-scoped audit rows and per-instance entitlement snapshots; `POST /admin/tenants/{id}/export` returns both plus counts (`tenant_lifecycle` 6, real-PG `entitlements_archive_pg` 1) |
| Data scope `DeptAndSub` | `expand_dept_subtree` + list filtering; new unit and route-level tests |
| Scheduled projection + retention | `ops/system_jobs.rs` (2 tests), handler + cron registration in `wiring/jobs.rs`; purge is dry-run unless `FORGE_TENANT_PURGE_APPLY` |
| Rate-limit 429 / impersonation / approvals at HTTP level | `rate_limit_http` 1, impersonation handler 2, `approval_guard_http` 1 |
| Orphan-membership migration | `0008_orphan_memberships.sql` + the users route strict rule (compatibility branch removed); system lib 210 |
| API-key scope capping | `api_key_permissions` (intersection, rejects fully-out-of-scope keys); server lib 135 |
| Drill CI wiring | `release-drill` job in `.github/workflows/ci.yml` (postgres service, artifact upload) |

## Not delivered

Only environment-bound checks remain:

1. A real third-party IdP / webhook endpoint. The suites now cover loopback
   HTTP: an actual token endpoint served over TCP for OIDC, signed SAML
   assertions, and a real TCP webhook receiver — but never a live vendor.
2. SAML against a real IdP metadata document (the compact assertion format is
   the adapter's own contract).

## Unverified

- Five unit tests that existed in the working tree before it was accidentally
  overwritten were not reconstructed verbatim; equivalent masking/visibility
  coverage was written instead (see the ledger incident entry).
- `forge-auth --test pg_auth_store -- --ignored` needs `FORGE_DATABASE_URL`;
  `postgres_login_authenticate_and_disable` fails on the shared, stale `forge`
  database (`forge_users.email` missing) and must run on a freshly migrated one.
- Browser/e2e suites were not executed in this session.
- Webhook delivery is verified against a local TCP stub, not a third-party
  endpoint.

## Re-running the evidence

```powershell
$env:RUSTFLAGS='-C debuginfo=0'; $env:CARGO_BUILD_JOBS=4
$env:FORGE_TEST_DATABASE_URL='postgres://postgres:<pass>@127.0.0.1:5432/forge'

cargo test -p forge-secret
cargo test -p forge-events
cargo test -p forge-admin-runtime
cargo test -p forge-web-axum
cargo test -p forge-module-system --lib --features "platform-console postgres"
cargo test -p forge-module-system --features postgres --test tenant_lifecycle --test data_authz
cargo test -p forge-module-integrations --features postgres
cargo test -p forge-admin-server --lib
cargo test -p forge-admin-server --test webhook_http

powershell -NoProfile -File scripts/check-standards.ps1
powershell -NoProfile -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
node scripts/check-migrations.mjs
node scripts/check-docs-links.mjs
node scripts/check-docs-claims.mjs
node scripts/check-docs-meta.mjs
```

## Notes for the next session

- The working tree is intentionally uncommitted; reviewing it as one diff is the
  intended review path.
- The W6 plan file itself is mojibake (an earlier session wrote it through a
  GBK/UTF-8 round trip; the damage is not reversible byte-for-byte), so its
  checkbox list is not maintained. W6 evidence lives in the tests and the
  ledger instead: host/IP policy, MFA gate, impersonation, approvals, API keys.
- Never rewrite UTF-8 sources with PowerShell `Set-Content`; use the edit/patch
  tools (this caused a real data loss, recorded in the ledger).
- The ledger lives at
  [`.superpowers/sdd/tenant-product-scoping-fixes/progress.md`](../../.superpowers/sdd/tenant-product-scoping-fixes/progress.md).
## What changed in the final sweep

| Item | Result |
|------|--------|
| Product projection | orge_read_model_product (migration 0009) + job upsert + real-PG test |
| Baseline freeze gate | scripts/check-baseline-frozen.mjs with a 3-case 
ode:test contract and CI wiring |
| API-key bypass | removed: the resolver runs for key sessions too and the result is capped by the session snapshot; SessionRecord::permissions added (serde default) |
| Tenant lifecycle HTTP | POST /admin/tenants/{id}/{suspend,resume,request-delete,cancel-delete} + mapping tests + handler tests |
| Tenant lifecycle UI | status tags, suspend/resume/request/cancel/export actions on the console tenants page + vitest |
| OIDC over HTTP | loopback token endpoint test exercising the real blocking HttpTokenClient |
| Real-PG auth suite | pg_auth_store now uses a dedicated database; both tests pass |
| Playwright e2e | pps/forge-admin/web/e2e (login shell + fallback), 	est:e2e, CI rowser-smoke job; verified locally 2 passed |
| Lost tests | three reconstructed user-directory tests (dept scope exclusion, soft delete, cross-tenant listing); original text is unrecoverable |
| Plan documents | W6 and W8 plans rewritten in UTF-8 (the originals were damaged by a GBK/UTF-8 round trip) |

Verification for this sweep: system lib **229**, server lib 135, auth suites
(including real PG) green, frontend 156 files / **549 tests**, Playwright 2/2,
all structural and documentation gates OK.
