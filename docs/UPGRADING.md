---
audience: maintainer
status: active
title: Upgrading Forge
---

# Upgrading Forge

**Until the first production release, an "upgrade" is a rebuild**: drop the
database and let the current baselines recreate it. Development databases hold
no data that must survive, baselines may be rewritten or folded, and no data
migration or N-1 compatibility work is expected. The forward-only rules below
(breaking baselines, no historical replay, no dual-read of retired formats)
apply from the first production release onward.

Newest first. Each section is a breaking upgrade step;
run the matching migration and verification before the next one.

## Contents

- [role productization baseline reset (fresh database required)](#2026-12-17-role-productization-baseline-reset-fresh-database-required)
- [product session scope and identity domains](#product-session-scope-and-identity-domains)
- [product catalog menu (MenusSeeder v14)](#product-catalog-menu-menusseeder-v14)
- [Tenant products and shell projection](#tenant-products-and-shell-projection)
- [versioned migrations (ADR-033)](#versioned-migrations-adr-033)
- [platform admin console navigation](#platform-admin-console-navigation)
- [flat application menus (no forge.app.* roots)](#flat-application-menus-no-forgeapp-roots)
- [ModuleKind Hosted + app-catalog wire](#modulekind-hosted-app-catalog-wire)
- [remove distribution CPS accrual surface](#remove-distribution-cps-accrual-surface)
- [TenantScope is Tenant | Global only (ADR-031 §7)](#tenantscope-is-tenant-global-only-adr-031-7)
- [distribution levels and commission modes](#distribution-levels-and-commission-modes)
- [distribution catalog + line accrual](#distribution-catalog-line-accrual)
- [`FORGE_TENANT_MODE=single|multi` (MT1)](#forge_tenant_modesinglemulti-mt1)
- [RLS + tenanted envelopes in the same baseline (MT3)](#rls-tenanted-envelopes-in-the-same-baseline-mt3)
- [application menu roots (W1c)](#application-menu-roots-w1c)
- [remove orders + affiliate modules (W1b)](#remove-orders-affiliate-modules-w1b)
- [commerce phase 2 + CMS](#commerce-phase-2-cms)
- [commerce module rewrite](#commerce-module-rewrite)
- [single baseline per owner (no schema_vN fragments)](#single-baseline-per-owner-no-schema_vn-fragments)
- [schema baseline reset (fresh database required)](#schema-baseline-reset-fresh-database-required)
- [List query contract](#list-query-contract)
- [Rust 1.98](#rust-198)
- [Frontend: Ant Design 6](#frontend-ant-design-6)
- [Auth token, metrics, and cache changes](#auth-token-metrics-and-cache-changes)
- [Verification](#verification)

## 2026-12-17: role productization baseline reset (fresh database required)

Roles now own their product. `forge_roles` gains `product_id` (the product the
role belongs to) and `system` (a role derived from a product); the app-grant
model is gone. This is a pre-release breaking reset folded into the owner
baselines, with the same policy as the
[schema baseline reset](#schema-baseline-reset-fresh-database-required): there is
**no in-place upgrade**, a database created by an earlier build must be rebuilt.

Schema changes:

- Host baseline: `forge_roles` carries `product_id` / `system` and no longer
  `builtin` or `source_template_id`; the `forge_role_templates` table and its
  foreign key are removed; `forge_sessions` no longer carries `app_key`.
- System baseline: the `forge_user_apps` table (user application grants) and its
  constraints/indexes are removed.

Behavior changes:

- **Session.** The session scope is `tenant + product`; there is no application
  binding. `POST /admin/session/product` binds a product and rotates the
  session; a tenant switch clears the product binding.
- **Product entry.** Login candidates are the `product_id` of the active roles
  the bound membership lists (tenant domain ∩ the tenant's assigned products).
  The super administrator (`is_super_admin`) sees the whole catalog. Zero
  candidates fails login with `no_product_granted`; several leave the session
  unbound and the client binds one through the picker
  (`product_selection_required`). The old `no_app_granted` /
  `app_selection_required` codes and `/admin/session/app` are gone.
- **Menus and routes.** Navigation and Admin route scope are the union of the
  bound product's applications (explicit product menu ceiling + Hosted
  features); role `menu_ids` / permission codes still narrow it. A route outside
  the product's applications answers `product_scope_denied`.
- **Roles.** Every role belongs to a product: system roles (`sys:{product}` and
  `{tenant}:sys:{product}`) are immutable through the console
  (`system_role_immutable`); business roles must keep `menu_ids` inside the
  product ceiling (`role_menu_out_of_product`). A tenant role is bound to the
  session product (`product_required` / `product_not_assigned`), a deployment
  role to a named catalog product (`product_required` / `product_unknown`).
- **Role templates removed.** `/admin/role-templates` (list, create, update,
  delete) is gone with the `tpl-operator` seed and `source_template_id`: a role
  is never derived from a blueprint, only from a product or from operator input.
- **Product save.** It re-derives the deployment and every assigned tenant's
  system role, withdraws the system role of a tenant no longer assigned, and
  clamps the product's business roles to the new ceiling.
- **Tenants.** Administrators are named with `admin_user_ids` (multi-select) and
  are the holders of the tenant system roles; a tenant is created with at least
  one administrator, and a create or edit naming none is refused
  (`tenant_admin_required`). Tenant create issues only product-derived system
  roles. Unassigning a product deletes the tenant's
  roles of that product (`tenant.product.remove` audit).
- **Seeds.** `ProductSeeder` only inserts products `products.toml` gained
  (missing ids, never overwriting operator edits); `MenusSeeder` stays at v14.
  The second-tenant sample account (`tenant_b_admin`) is role-less and holds no
  wildcard — the `*` is the `is_super_admin` flag only; a sample row that still
  carried it is repaired once by the sample seeder v3
  (`forge.host.tenant-sample`).

Upgrade procedure:

1. Back up application data using your normal database backup process.
2. Create a new empty PostgreSQL database.
3. Point `FORGE_DATABASE_URL` at the new database and boot the new build once
   so the Host and enabled Module baselines apply.
4. Import only the application data you intend to keep: users, tenants and
   memberships, products, and roles with their `product_id` / `system` values.
   Drop `app_key`, `builtin` and any `forge_user_apps` rows from the import.
5. Verify `/ready`, then retire the old database.

Do not run the `forge_user_apps` backfill quoted in the next section: the table
and the `builtin` role flag it reads no longer exist in this baseline.

## 2026-12-16: product session scope and identity domains

> **Superseded** by the 2026-12-17 role productization baseline reset above: its
> application grants, `builtin` role flag, `ProductSeeder` v2 backfill and
> `no_app_granted` remediation no longer apply. Keep this section as history
> only and follow the reset procedure instead.

Sessions now bind a **product** ([design](./superpowers/specs/2026-12-16-product-scope-and-domains-design.md)); applications remain composition units.

- Migrations: the versions this section named were folded into one v1 baseline
  per owner on 2026-12-17, so none of them exists as a separate file any more.
  A database created by an earlier build cannot be upgraded in place — rebuild
  it per the reset above.
- Existing sessions carry no `product_id`: **re-login** after upgrading; the
  product picker appears when more than one product is available.
- `is_platform_admin` is renamed to `is_super_admin`; a user with **no tenant
  membership** is a platform-domain principal (Global). Tenant switching is
  tenant-domain-only and clears the product binding.
- Products may include the platform application; a new `tenant.admin` product
  (users/roles/departments/settings) is assigned to newly created tenants.
  Platform-only menus cannot be granted to tenant roles (`platform_only_menu`).
- `ProductSeeder` v2 inserts newly shipped products (`platform.console`,
  `tenant.admin`) into existing databases and backfills an empty
  `home_path`/`icon`; titles, apps and menu scope remain operator-owned.
  Existing products keep their app composition: to sell the mall+CMS suite,
  edit `commerce.suite.apps` in the product catalog after upgrading.
- Multi-tenant deployments: grant the product applications to existing users
  (otherwise login reports `no_app_granted`). Minimal backfill for tenant builtin
  admins — review before running:

```sql
INSERT INTO forge_user_apps (user_id, app_key, scope, tenant_id, created_at_unix_ms)
SELECT m.user_id, a.app_key, 'tenant', m.tenant_id, 0
FROM forge_user_tenants m
JOIN forge_roles r ON r.id = ANY(
  SELECT jsonb_array_elements_text(m.role_ids)::text
) AND r.tenant_id = m.tenant_id AND r.builtin
JOIN forge_tenant_products tp ON tp.tenant_id = m.tenant_id
JOIN forge_product_apps a ON a.product_id = tp.product_id
ON CONFLICT DO NOTHING;
```

- `FORGE_RUN_SEEDS=false`: run seeds once (or insert the two products and the
  `system.products` menu manually) and apply the backfill above.

## 2026-12-16: product catalog menu (MenusSeeder v14)

The runtime product catalog added a `system.products` seed ("产品目录" under
身份与权限). MenusSeeder **v14** (`v14-product-catalog-menu`) re-runs the menu
sync so existing databases pick it up; a v13 database would otherwise skip the
new seed.

- Default Admin `run_seeds=true` inserts the menu on boot.
- If `FORGE_RUN_SEEDS=false`, run seeds once or create the menu manually
  (`id = system.products`, parent `system`, path `/system/products`,
  permission `system.product.access`). No DDL in this step; the product tables
  come from system migrations v2–v6.

## 2026-12-15: Tenant products and shell projection

- Multi-tenant deployments now require `product_ids` (≥1) on tenant create;
  tenants without a product cannot bind a business application (`no_app_granted`).
- System-owner migrations: v2 `tenant_product` added `forge_tenants.product_id`;
  v3 `tenant_products` creates `forge_tenant_products`, backfills from the old
  column, and drops it (`-- contract`, pre-release). Add-on products are rows in
  the same table. After `migrate up`, ensure every live tenant has at least one
  row before operators log in:

```sql
-- Example: grant the commerce suite to active tenants without products
INSERT INTO forge_tenant_products (tenant_id, product_id, assigned_at)
SELECT id, 'commerce.suite', 0
FROM forge_tenants
WHERE status = 'active'
ON CONFLICT DO NOTHING;

-- Audit remaining gaps
SELECT t.id, t.name, t.status
FROM forge_tenants t
WHERE NOT EXISTS (
    SELECT 1 FROM forge_tenant_products p WHERE p.tenant_id = t.id
);
```

- System-owner migration v4 `product_catalog` adds `forge_products`,
  `forge_product_apps`, `forge_product_includes`. `products.toml` now **seeds an
  empty store only**; afterwards the database is authoritative and platform
  operators manage products at `/admin/product-catalog`
  (`/admin/products` remains CRM-owned) with `system.product.access/update`.
  `GET /admin/tenants` returns `product_ids`.
- `products.toml` is validated against the boot `AppCatalog`: an Admin profile
  that disables an app listed in any product fails closed at boot.
- Products may add include overrides to disable **optional** shell packs for an
  app (required packs cannot be disabled):

```toml
[[product.includes]]
app_key = "forge.app.mall"
disabled = ["content.editorial"]
```

  Effective shells are resolved per tenant (multi-product: a pack is disabled
  only when every product entitling the app disables it); product assignment
  changes invalidate the process-local shell cache and revoke sessions.
- Application sidebars may contain synthetic `shell.embed.<pack>` directories
  (identity / dictionaries / content). They are response DTOs, never DB rows.
- `/admin/users|roles|depts|dict-*` and `/admin/cms/*` are now application-scoped;
  a bound app only reaches them through its shell allowlist.
- System-owner migration v6 `product_catalog_version` adds a singleton version
  row; every product write bumps it and `NOTIFY forge_product_catalog` wakes
  other instances immediately (5s version poll is a reconnect fallback).
- System-owner migration v5 `product_features` adds `forge_product_features`.
  Hosted modules are product-installable via `Product.features` (host App must be
  in the same product); the default `commerce.suite` seed installs
  `forge.module.distribution`. Uninstall is soft (data retained). Admin
  menus/routes, member routes and distribution jobs all read the same feature
  entitlement; Hosted still requires Profile/Bundle enablement. A product
  feature whose Hosted module is not enabled in the profile fails boot closed;
  the v5 backfill assumes the default Admin profile (distribution enabled).

## 2026-12-15: versioned migrations (ADR-033)

Owners now upgrade forward-only through ordered migration versions instead of
recreating databases. v1 baselines are frozen at the first production release;
later changes append `src/migrations/NNNN_*.sql` fragments.

- New `forge-admin migrate status|up|verify` commands and
  `FORGE_MIGRATION_MODE=boot|verify|off`. Production pods should use `verify`;
  run `migrate up` as a pre-deploy Job (it holds the global advisory lock and
  installs RLS for new tables).
- Same-release DDL must be additive; destructive changes ship one release
  later (expand-contract). Destructive fragments need a `-- contract:` note.
- Development databases are recreated once now; afterwards use `migrate up`.
- See `docs/MIGRATIONS.md` for authoring, rollout and rollback.

## 2026-12-15: platform admin console navigation

Platform administrators no longer enter the application picker when multiple
apps are enabled: login binds `forge.app.platform`, the sidebar shows all
role-visible menus, and Admin route `app_scope` is waived for them. Ordinary
multi-app users are unchanged. No database migration.
([spec](./superpowers/specs/2026-12-15-platform-admin-console-nav-design.md)).

## 2026-12-15: flat application menus (no forge.app.* roots)

Supersedes W1c application menu roots
([spec](./superpowers/specs/2026-12-15-app-menu-flat-nav-design.md)).

- MenusSeeder **v13** (`v13-flat-app-menus`) re-runs sync: deletes stale
  `forge.app.*` seed rows and cleans those ids from role `menu_ids`.
- Default Admin `run_seeds=true` picks this up on boot. If
  `FORGE_RUN_SEEDS=false`, delete `forge.app.*` menu rows (and clean role
  `menu_ids`) manually, or run seeds once.
- **admin_edited orphans:** seeder sync skips rows with `admin_edited = true`,
  so a previously customized `forge.app.*` root (or a child still parented under
  one) can remain after v13. Inspect and reparent or delete before relying on
  the flat tree:

  ```sql
  -- Find retired roots / children still hanging under them
  SELECT id, parent_id, title, owner_id, admin_edited
  FROM forge_menus
  WHERE id LIKE 'forge.app.%'
     OR parent_id LIKE 'forge.app.%';

  -- Example: lift children to top-level, then drop the retired root
  UPDATE forge_menus SET parent_id = NULL
  WHERE parent_id = 'forge.app.mall';
  DELETE FROM forge_menus WHERE id = 'forge.app.mall';
  UPDATE forge_roles
  SET menu_ids = COALESCE((
    SELECT jsonb_agg(to_jsonb(elem))
    FROM jsonb_array_elements_text(menu_ids) AS elem
    WHERE elem <> 'forge.app.mall'
  ), '[]'::jsonb);
  ```

  Menu create/update rejects `parent_id` under `forge.app.*`
  (`menu.parent.app_key_retired`) and cross-application parents
  (`menu.app.domain`).
- Frontend menu cache namespace is `forge_menu_tree:v4` (stale v3 trees ignored).
- Application picker title/icon/home come from `ApplicationSurface`, not menu
  roots. Hosted menus (e.g. distribution) may be top-level directories scoped by
  owner → host app_key.

## 2026-12-15: ModuleKind Hosted + app-catalog wire

`ModuleKind::Plugin` is now `Hosted` (JSON `"hosted"`). `/admin/app-catalog`
returns `data.hosted` instead of `data.plugins`. Update any external clients
that read that field; the Admin UI already follows the new shape.

## 2026-12-15: remove distribution CPS accrual surface

Deleted the parallel `distribution.plan` Admin CRUD / Capability path and the
`distribution_accrual` table. Member-network commissions
(`distribution_commission` + `distribution.accrue_order` jobs) are the only
product path. Drop stale `distribution.plan.*` role grants and recreate
development databases so the removed table is gone.

## 2026-12-15: TenantScope is Tenant | Global only (ADR-031 §7)

`TenantScope::SingleTenant` and the jobs/outbox `single_tenant` column value
are gone. `FORGE_TENANT_MODE=single` stamps `Tenant(default)`; envelopes and
persisted rows use `tenant`/`global` only. Job JSON without an explicit
`tenant` field fails closed (no serde legacy default). Assistant `scope_key`
is `tenant:<id>` (e.g. `tenant:default`), not `single-tenant`. Recreate
development databases.

## 2026-12-15: distribution levels and commission modes

New `distribution_level` and `distribution_region_agent` tables; the tenant rule
gains `commission_mode`, self/invite/region defaults and cents pairs;
`distribution_member` gains `level_id`,
`level_manual` and `level_changed_at_unix_ms`; `distribution_catalog_rule` gains
`level_id`, `mode` and cents columns and a level-aware unique key;
`distribution_commission` gains `kind`, level/mode/region snapshots and
`quantity` with a kind-aware unique key. Recreate development databases (no
`ALTER` replay). Existing commissions keep their applied snapshot; the refund
fallback now allocates by distinct source base.

## 2026-12-15: distribution catalog + line accrual

`distribution_catalog_rule` is new and `distribution_commission` gains
`product_id` / `sku_id`. This changes the distribution Module baseline, so
recreate development databases (there is no `ALTER` replay). New commissions
from settled lines use `source_id = order_id#sku_id`; existing whole-order rows
keep `source_id = order_id` and still reverse through the lines-empty fallback.

## 2026-12-14: `FORGE_TENANT_MODE=single|multi` (MT1)

`FORGE_TENANT_MODE` no longer accepts `off|required` (or aliases such as
`0|1|true|false|on|none`). Valid values are:

- `single` (default when unset) — always stamps/filters the reserved tenant
  `default`; no tenant picker.
- `multi` — resolve an effective tenant from trusted request context; missing
  tenant fails closed with `tenant_required`.

There is no compatibility alias. Both modes enforce tenant row scope (there is
no “off”). Update deployment env and **recreate development databases**: the
host baseline adds `forge_user_tenants`, session `binding_kind`/`tenant_id`/
`app_key`, `forge_users.is_platform_admin`, and login-log tenant columns.

## 2026-12-14: RLS + tenanted envelopes in the same baseline (MT3)

The baseline now folds in Postgres row-level security and the remaining tenant
columns. Recreate any pre-baseline database (there is no `ALTER` replay):

- `forge_outbox` and `forge_jobs` / `forge_jobs_dead` store
  `tenant_scope` + `tenant_id` (CHECK rejects empty-string sentinels).
- AI routes/targets and assistant KB documents use nullable `tenant_id`
  (`NULL` = deployment row, real id = tenant override) with
  `UNIQUE NULLS NOT DISTINCT`; the legacy empty-string sentinel is gone.
- `forge_saved_views` carries `tenant_id`; saved views are per tenant.
- `forge_audit` and `forge_notifications` are tenant-filtered on write and read.
- Storage object keys are `tenant/{tenant_id}/uploads/...`.
- Boot installs `FORCE ROW LEVEL SECURITY` policies on every tenant-owned table
  and fails closed when a new table is unclassified. Exemptions are documented
  in `docs/ops/MULTI-TENANCY.md`.
- Serve the app with a role that is **not** superuser and does **not** have
  `BYPASSRLS`; use a privileged role only for migrations, then a limited request
  role. The host logs a warning when the request role bypasses RLS.

## 2026-12-14: application menu roots (W1c)

> **Superseded** by the 2026-12-15 flat application menus section above.

Admin menus previously hung under `forge.app.*` roots. The legacy `business`
directory remains retired. Older caches used `forge_menu_tree:v3`.

## 2026-12-14: remove orders + affiliate modules (W1b)

Deleted `forge.module.orders` and `forge.module.affiliate` (crates, host
features, Admin routes/permissions/menus, sample seeds). Payment settlement
now has a single product sink (mall). The `distribution_hooks` contribution
slot is gone; operators with stale role menu grants for removed nodes should
re-save roles. Recreate development databases if those module ledgers remain.

## 2026-12-14: commerce phase 2 + CMS

Mall gains cart, coupons, returns, reviews, invoices, logistics events,
reports, currency/tax and payment bridges. New `forge.module.cms` owns
`cms_content`. Both change Module baselines; recreate development databases.

## 2026-12-14: commerce module rewrite

`forge.module.mall` is now the standard commerce core
(`docs/COMMERCE.md`). Its baseline replaces the former toy `mall_order` table;
the module no longer depends on `forge.module.distribution`. Recreate
development databases and enable `module-mall` plus `forge.module.mall` in the
Profile. Single-merchant mode seeds `FORGE_MALL_DEFAULT_MERCHANT` (default
`default`); set `FORGE_MALL_MODE=multi` for marketplaces.

## 2026-12-13: single baseline per owner (no schema_vN fragments)

Module schemas are now one final `schema-baseline.sql` per Module. The former
`schema_v2…v8` / `schema_v2_tenant` fragments (AI, CRM, member, mall,
distribution, affiliate) were folded into the final table definitions and
deleted; `migration_fragments()` returns exactly one local version **1** per
Module. Recreate development databases instead of replaying old fragments.

## 2026-12-12: schema baseline reset (fresh database required)

All historical Host and Module migration fragments were removed. Every ledger
owner now starts at local version **1** named `schema-baseline`:

- Host: `forge.host` / `0001 schema-baseline`
- Modules: `forge.module.*` / `0001 schema-baseline`
- Ledger: `forge_schema_migrations` + `forge_schema_migration_attempts`

The role model is menu-node only: `forge_roles` carries `menu_ids` / `data_scope`.
The legacy `forge_roles.permissions` column and its one-shot RBAC data seeder are
not part of the baseline.

There is no cutover from `forge_migrations`, `forge_plugin_migrations`, or old
`forge.extension.*` owners. A database created by an earlier build cannot be
upgraded in place by this release: its old ledger is intentionally not read.

Upgrade procedure:

1. Back up application data using your normal database backup process.
2. Create a new empty PostgreSQL database.
3. Point `FORGE_DATABASE_URL` at the new database and boot the new build once
   so the Host and enabled Module baselines apply.
4. Import only the application data you intend to keep.
5. Verify `/ready`, then retire the old database.

Do not copy `forge_migrations`, `forge_plugin_migrations`, or old
`forge_schema_migrations` rows into the new database.

## List query contract

Admin list endpoints accept only the canonical contract:

- `pagination[page]` — 1-based page number
- `pagination[pageSize]` — bounded page size
- `q` — keyword search
- `filters[i][field]`, `filters[i][operator]`, `filters[i][value]`
- `sorters[i][field]`, `sorters[i][order]`

Retired aliases now fail closed with HTTP 400:

- `_start`, `_end`, `_limit`
- `start`, `offset`, `limit`
- `_sort`, `_order`, `sort`, `order`
- Refine `expand` / `meta` parameters

Array filter values use a JSON array string in `filters[i][value]`.

## Rust 1.98

The workspace MSRV is Rust **1.98**. CI builds
`cargo check --workspace --all-targets --all-features` on this toolchain.
OpenDAL is on 0.60 and SQLx on 0.9.1.

## Frontend: Ant Design 6

The Admin web shell uses Ant Design 6, `@ant-design/icons` 6, and
`@ant-design/pro-components` 3. The React 19 compatibility patch for Ant Design
5 was removed. Vite 8, Vitest 5, TypeScript 6, and the React plugin 6 are the
supported build/test toolchain.

If you maintain custom Admin pages:

- replace ProTable `hideInSearch` with `search: false`
- use `styles.body` for Modal body styles
- remove `@ant-design/v5-patch-for-react-19`

## Auth token, metrics, and cache changes

- `POST /auth/login`, `POST /auth/mfa/challenge`, and WebAuthn MFA finish return
  the session token only when the caller sends `X-Forge-Return-Token: true`.
  Browsers continue to use the HttpOnly cookie.
- `GET /metrics` accepts only `Authorization: Bearer <FORGE_METRICS_TOKEN>`;
  query-string tokens are rejected.
- `FORGE_CACHE_DRIVER` and `FORGE_CACHE_NAMESPACE` were removed from the product
  host. `forge-cache` remains an optional framework crate.

## Verification

Run the normal release gates after upgrading:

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

