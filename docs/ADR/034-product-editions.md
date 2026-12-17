# ADR-034: Product SKUs (profiles) with a compiled-out platform console

Status: Accepted (2026-12-17)
Date: 2026-12-17

## Context

Private delivery of individual products requires a minimal unit: the product's
modules plus the runtime kernel, without the platform architecture core. Today
the single `forge-admin` binary links `forge-module-system` unconditionally and
carries the product/tenant/menu management console, and the web bundle ships
every page chunk (runtime filtering only). Compile-time absence, not runtime
hiding, is the accepted criterion for a minimal unit.

The delivery形态 is "different products, repeatedly delivered on-premise",
which rules out per-customer feature combinations. The repository vocabulary is
Module / Bundle / Profile (ADR-021); a SKU must not add a sixth noun.

## Decision

1. **A SKU is a profile.** The compile feature set lives in the SKU's profile
   file as `[compile].features`, next to `name` / `bundles` / `modules`. The
   profile is the single authority for both runtime enablement and build
   parameters — one file, no second registry. The first two SKUs are
   `platform` (console + all product bundles, SaaS) and `commerce` (base +
   commerce + payments, no console). Every SKU lists its features explicitly
   (no reliance on Cargo `default`, which only serves local development).
   `[compile].features` must cover every non-always-linked module enabled by
   the SKU's bundles (no orphan compile features that the profile never
   enables). Startup `validate_profile` fails closed in both directions for
   profiles that declare `[compile]`: declaring `module-console` while the
   binary did not compile it is rejected, and omitting `module-console` while
   the binary compiled it is rejected too (profile is authoritative; features
   only trim the binary). Profiles without `[compile]` keep the legacy
   validation. A build-time cross-check
   (`build-profile --check`) requires every module enabled by the profile's
   bundles to have its feature in `[compile].features` (always-linked modules
   excepted), so `modules.toml`, bundles and the profile cannot drift
   silently.
2. **The console is a feature-gated subdomain of system.**
   `forge-module-system` carries a Cargo feature `platform-console`; the host
   feature `module-console` forwards to it and is part of the platform SKU's
   `[compile].features`. The control surface — product / tenant /
   product-catalog / menu management route registrations, the console
   route-scope prefixes (`console_route_prefixes()`; `ADMIN_ROUTE_PREFIXES`
   stays kernel-only), the four platform menu seeds, their permission codes,
   and the console `AdminResourceSpec`s (`system.tenants`, `system.menus`) —
   compiles only under that feature. **Accepted absence means the
   registration surface is gone** (route catalog / prefixes / seeds /
   permission codes / AdminResource mounts / frontend page list → HTTP 404),
   not that every handler source file is deleted from the system crate:
   handlers may remain with `dead_code` tolerance under ADR-023 (no separate
   console crate; exporting the 10-store catalog contract would pollute
   `-api`). The kernel routes (`/admin/products/mine`,
   `/admin/session/product`, `/admin/menus/tree`, tenant/product resolution at
   login) stay unconditional. No ConsoleState or route-mount changes; URLs,
   resource ids, permission codes and menu ids are unchanged. Route-scope
   ownership is single-sourced in module contributions; the host's
   `GLOBAL_ADMIN_PREFIXES` exemptions are host policy and do not move.
3. **Frontend bundles are generated per SKU.** The SKU binary exports
   `admin-schema.json` (including `compiled_modules` / `compiled_features`
   build metadata); the generator emits `active-keys.ts` and
   `runtime/bundled-pages.ts`; `runtime/registry.ts` imports only active page
   metas. Module/console-owned shell keys activate only when the SKU compiled
   their module/feature. Inactive pages never enter the dependency graph.
   `import.meta.glob` full page discovery is forbidden.
4. **Trim scope is the console only.** A SKU removes the management surfaces
   (routes, menu seeds, pages, resource pages); it never removes kernel
   mechanisms or their schema: tenancy (`default` tenant, `tenant_id`, RLS),
   the product model and binding, identity domains, RBAC, sessions, menu
   resolution, and ops surfaces (monitor/ops/AI/payment configuration) stay in
   every SKU. Single-tenant/single-product deployments do not "remove" tenants
   or products outright — the switch/picker code and data remain and simply do
   not trigger. Anything not cleanly separable stays and is constrained at
   runtime by menus and authorization; no effort is spent on cosmetic
   deletion.
5. **Minimality is verified on both ends.** strip matrix asserts, for a
   non-platform SKU: no console route catalog entries, no console menu
   seeds or permission codes, no console `AdminResourceSpec`s, and kernel
   behavior (login, session product binding, `default` tenant, RBAC, menus)
   intact. Frontend absence is asserted when active keys omit console pages
   (bundled-pages manifest has no `modules/console/**` import and no console
   key) for a product SKU schema export + build; platform builds keep those
   keys.

## Consequences

- Existing admin deployments are the `platform` SKU: no behavior or URL
  change, no database rebuild.
- A private SKU's feature set is its profile's `[compile].features`, built with
  `--no-default-features`, and ships one product seed. Build the binary with
  that feature list; boot with `--profile` pointing at the SKU profile; embed
  the SKU product seed by setting `FORGE_PRODUCTS_FILE` at **compile** time
  (see [CONFIGURATION.md](../CONFIGURATION.md#product-skus-adr-034)).
- A private SKU runs `FORGE_TENANT_MODE=single`; the customer administrator
  is a deployment (platform) domain administrator, so `platform_only_menus`
  keeps its meaning and ops surfaces (payment/AI/integration config) stay
  grantable to that administrator without relaxing the rules.
- Adding a SKU is an architecture review (this ADR), not a per-delivery
  configuration knob.
- Domain-based tenant entry is a deployment-time capability layered on top of
  the kernel and is out of scope here.

Design: [2026-12-17 product editions design](../superpowers/specs/2026-12-17-product-editions-design.md).
Plan: [2026-12-17 product editions plan](../superpowers/plans/2026-12-17-product-editions.md).
