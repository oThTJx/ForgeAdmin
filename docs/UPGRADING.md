# Upgrading Forge

Forge now upgrades through explicit breaking baselines. It does not replay
historical migrations and it does not dual-read retired formats.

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
