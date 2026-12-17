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
   commerce, no console). Every SKU lists its features explicitly (no reliance
   on Cargo `default`, which only serves local development). Startup
   `validate_profile` fails closed when `[compile]` declares `module-console`
   but the binary did not compile it (profile is authoritative; features only
   trim the binary). A build-time cross-check (`build-profile --check`) requires
   every module enabled by the profile's bundles to have its feature in
   `[compile].features` (always-linked modules excepted), so `modules.toml`,
   bundles and the profile cannot drift silently.
2. **The console is a separate platform module.** `forge.module.console`
   (feature `module-console`, admin bundle only) owns the product / tenant /
   menu management routes, menu seeds and permission codes. It depends on
   `forge-module-system` one way and receives its own `ConsoleState` (catalog,
   products, sessions, invalidation, audit) from the host — it never borrows
   `SystemState`, so login/MFA/captcha/webauthn state cannot leak into the
   console boundary. URLs, resource ids, permission codes and menu ids are
   unchanged. System keeps the data model, binding, entitlement and
   role-product mechanics — these are the kernel, not the console. Route-scope
   ownership is single-sourced in module contributions; the host's
   `GLOBAL_ADMIN_PREFIXES` exemptions are host policy and do not move.
3. **Frontend bundles are generated per SKU.** The SKU binary exports
   `admin-schema.json`; the generator emits `active-keys.ts` and
   `bundled-pages.ts`; `runtime/registry.ts` imports only active page metas.
   Inactive pages never enter the dependency graph. `import.meta.glob` full
   page discovery is forbidden.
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
   non-platform SKU: no console module entry, no console route catalog
   entries, no console menu seeds, no console frontend chunks, and kernel
   behavior (login, session product binding, `default` tenant, RBAC, menus)
   intact.

## Consequences

- Existing admin deployments are the `platform` SKU: no behavior or URL
  change, no database rebuild.
- A private SKU's feature set is its profile's `[compile].features`, built with
  `--no-default-features`, and ships one product seed.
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
