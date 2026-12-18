---
audience: maintainer
status: active
title: Upgrading Forge
---

# Upgrading Forge

**Until the first production release an "upgrade" is a rebuild**: drop the
database and let the current baselines recreate it, then boot the build with
seeds enabled. Development databases hold no data that must survive, baselines
are rewritten directly, and **no in-place migration, backfill, compatibility
column, legacy table or alias is provided**.

From the first production release onward the forward-only rules (frozen
baselines, ordered migration fragments, expand-contract) apply.

## 2026-12-18: TenantProduct instance scoping and three-layer configuration

This pre-release baseline reset adds the TenantProduct instance dimension to
identity, configuration, business data and async work (design:
`docs/superpowers/specs/2026-12-18-tenant-product-scoping-design.md`):

- **Product instances.** `forge_tenant_products` is replaced by
  `forge_tenant_product_instances` (`id` = stable `tenant_product_id`, unique
  `(tenant_id, product_id)`, status `active | disabled | uninstalled`).
  Unassigning a product soft-uninstalls the instance and keeps its data/config;
  reassigning reactivates the same id. Deleting a tenant cascades instances.
- **Public/member product routes.** Product-scoped member/public APIs require
  `X-Forge-Tenant-Product: {tenant_product_id}` validated as an active instance
  of the caller tenant; tenant identity/inbox routes (`/member/auth/*`,
  `/member/messages*`, `/member/messaging/preferences`) stay tenant-level and
  need no header. CMS public/member reads require the product context; global
  tenant-less CMS rows are removed.
- **Sessions.** `forge_sessions.tenant_product_id` is required for `product`
  shells and forbidden on `control` / `tenant_base` shells. `/auth/me` and
  product bindings return the instance id; Postgres pools set both
  `app.tenant_id` and `app.tenant_product_id` (`""` when unbound).
- **Three explicit config scopes.** Settings, integrations, AI provider
  connections, payment bindings/methods and business messaging config use
  `deployment (Platform) | tenant | tenant_product` with no cross-scope
  fallback. `forge_settings` keeps its `scope` column (now also accepts
  `tenant_product`); the other config tables use `data_scope` +
  `tenant_id` + `tenant_product_id`. Platform self-use is deployment scope.
- **Product-scoped business data.** Mall/CMS/CRM/distribution tables plus
  payment attempts/notifications/refunds/rate limits and AI invocation/
  attempt/media/usage/budget ledger tables carry `tenant_product_id text NOT NULL` defaulting from
  `app.tenant_product_id` (missing context fails closed) with indexes; unique
  keys that were tenant-scoped now include the instance. RLS enforces exact
  tenant + product matching, and platform pools cannot read tenant product data.
- **Jobs/events/outbox.** `EventEnvelope`, `PendingEvent`, `JobEnvelope`,
  `JobInvokeContext`, `forge_outbox`, `forge_jobs` and `forge_jobs_dead` carry
  optional `tenant_product_id`. Creation stamps the current product context;
  relay/worker restore tenant + product context on execution. Queue tables stay
  outside tenant RLS because claim/settlement runs `Global`.

**Action:** rebuild the database; there is no in-place migration or backfill.

## 2026-12-17: control-plane / dual-scope / tenant RBAC baseline reset

This pre-release baseline reset folds the control-plane and dual-scope RBAC
model into the rewritten baselines:

- **Shells and menus.** `forge_menus.surface` is `control` | `base` |
  `capability` (NOT NULL; reads fail closed to `control`, writes require an
  explicit valid value). All seed menus and buttons declare an explicit surface;
  `monitor.*` menus are `base` after the dual-scope isolation suites.
- **Roles.** `forge_roles.product_id` and per-product system-role derivation are
  removed. Roles are deployment or tenant scoped; each tenant has a built-in
  Owner role (runtime-computed shell ceiling, never a materialized menu list).
  Deployment and tenant memberships stay in `forge_user_tenants` (mutually
  exclusive); deployment roles can never grant capability menus.
- **Products and Hosted modules.** Products store only `apps`, `features`
  (Hosted module ids) and `capability_menu_ids`; `menu_mode`,
  `forge_product_menu_scope` and `capability_packs` are gone from schema/API.
  `products.toml` / `products.commerce.toml` ship real products only (no
  `platform.console` / `tenant.admin`). Hosted modules declare 1..N hosts
  (App/Platform); payment, AI, integrations, distribution and business messaging
  are Hosted multi-host modules under `crates/modules/hosted/`; storage, inbox
  and the system transactional channel stay Platform.
- **Dual-scope foundation.** `forge_depts`, `forge_dict_*`, `forge_files`,
  `forge_file_upload_intents`, `forge_notifications`, `forge_login_logs`,
  `forge_audit` and business capability connection tables carry
  `data_scope ∈ {deployment, tenant}` + `tenant_id` with scope-aware unique
  indexes and RLS. Tenant rows and deployment rows never read each other.
- **Sessions.** `forge_sessions` stores `scope`, `identity_domain`,
  `product_id`, `perm_version` and `tenant_binding`, and **no permissions
  snapshot**; effective permissions are computed per request from the session
  shell ceiling ∩ role grants. Shell/tenant/product switches rotate the session
  id.
- **Users and activation.** `forge_users.email` is nullable, normalized and
  uniquely indexed where present; login resolves exact username first, then
  normalized email (`identifier_ambiguous` on duplicates). Activation tickets
  (`forge_activation_tickets`) store only a keyed hash with TTL, one-time use
  and resend revocation; activation delivery is queued in
  `forge_activation_outbox` and drained by the system-channel worker.
- **System channel and business connections.** `system_channel.*` deployment
  settings are control-only (encrypted at rest, masked in responses and audit);
  strip SKUs read the documented `FORGE_SYSTEM_*` environment variables.
  Business capability connections are resolved by explicit
  `data_scope ∈ {deployment, tenant}` with no cross-scope fallback and no
  `product_id` override column in this stage (superseded 2026-12-18 below:
  three scopes, including `tenant_product`, are now explicit).
- **Bootstrap accounts.** Single-tenant seeds create account A (deployment
  membership + `is_super_admin`, `FORGE_BOOTSTRAP_ADMIN_*`) and account B
  (default-tenant Owner, `FORGE_BOOTSTRAP_OWNER_*`), `A ≠ B`, with the
  documented password-change flag (`FORGE_BOOTSTRAP_FORCE_PASSWORD_CHANGE`,
  default `true`). Multi-tenant seeds only account A.

**Action (the only supported upgrade path):**

1. Back up the old database if you need any of its data.
2. Drop the old database and create an empty database.
3. Point `FORGE_DATABASE_URL` at the new database and boot the current build —
   the Host and enabled Module baselines apply and seeds run.
4. Verify `/ready` and sign in as the seeded account(s).

There is **no in-place upgrade, data backfill, import step or compatibility
path** for databases created by earlier builds.

## Verification

After a rebuild run the normal gates:

```powershell
cargo fmt --all --check
cargo check --workspace --all-targets --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
pnpm --filter forge-admin-web lint
pnpm --filter forge-admin-web typecheck
pnpm --filter forge-admin-web test
pnpm --filter forge-admin-web build
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

## Current runtime contracts

- **List queries.** Admin list endpoints accept only the canonical contract:
  `pagination[page]`, `pagination[pageSize]`, `q`, `filters[i][field]`,
  `filters[i][operator]`, `filters[i][value]`, `sorters[i][field]`,
  `sorters[i][order]`. Retired aliases (`_start`, `_end`, `_limit`, `offset`,
  `limit`, `sort`, `order`, `expand`, `meta`) fail with HTTP 400. Array filter
  values use a JSON array string.
- **Toolchain.** Rust 1.98 (`cargo check --workspace --all-targets
  --all-features`); OpenDAL 0.60; SQLx 0.9.1.
- **Frontend.** Admin web uses Ant Design 6, `@ant-design/icons` 6,
  `@ant-design/pro-components` 3, React 19, Vite 8, Vitest 5, TypeScript 6.
  Use ProTable `search: false` instead of `hideInSearch`, `styles.body` for
  Modal body styles, and no `@ant-design/v5-patch-for-react-19`.
- **Auth tokens / metrics.** `POST /auth/login`, `POST /auth/mfa/challenge` and
  WebAuthn MFA finish return the session token only when the caller sends
  `X-Forge-Return-Token: true` (browsers use the HttpOnly cookie). `GET /metrics`
  accepts only `Authorization: Bearer <FORGE_METRICS_TOKEN>`.
