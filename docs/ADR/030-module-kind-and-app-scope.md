# ADR-030: Module kind, host-bound modules, and application access scope

Status: Accepted
Date: 2026-12-14

**Amended 2026-12-15:** the former `Plugin` kind is renamed **`Hosted`**
(serialized `"hosted"`). Semantics are unchanged: it is a compile-time Module
that requires an enabled host. It is **not** an installable plugin package and
must not be confused with the banned `plugins/` packaging worldview.

**Amended 2026-12-16:** the session scope is upgraded from application to
**product**:

- `App` keeps its role as the composition unit (menu attribution, shell packs,
  route prefixes). What a login binds, and what menus/routes resolve against, is
  the selected **product** (`product_id` on the session).
- A product may include the **platform application**; tenant self-service (users,
  roles, departments, settings) ships as an explicit product menu ceiling, not as
  a special privilege.
- The super-administrator "see every application's menus" exception is removed:
  menus are `product apps ∩ granted apps` (further bounded by the product's
  explicit menu scope). The 2026-12-15 platform-admin console-navigation design
  is superseded.
- Route scope is the union of the product applications' shell prefixes.

**Amended 2026-12-17 (role productization implementation revision):** the
session product is **resolved from roles**, not from application grants.
This supersedes §4's grant model; §4.4 shell packs and §4.6 hosted features
stand unchanged.

- The session carries `tenant` (ADR-031) and one `product_id`, nothing else.
  There is no application binding: `forge_sessions.app_key` and the
  `forge_user_apps` grant table are deleted (baseline reset), together with
  `/admin/session/app` and `app_selection_required`. Scoped Admin routes refuse
  an unbound session with `product_selection_required`; a bound product whose
  applications do not cover the path answers `product_scope_denied`. `POST
  /admin/session/product` binds the product and rotates the session id/token.
- Login candidates are the `product_id` of the active roles the actor's bound
  membership lists — tenant domain ∩ the tenant's assigned products, deployment
  domain from the platform membership — intersected with the catalog. The super
  administrator (`is_super_admin`) is the single exception: the whole catalog,
  no role read and no tenant cap. Zero candidates is `no_product_granted`
  (login fails closed); several leave the session unbound until the picker
  binds one.
- Menus and routes are the union of the bound product's applications (its
  explicit menu ceiling + Hosted features). There is no user-application grant
  dimension: the product is the outer scope, and role `menu_ids` / permission
  codes still narrow what the actor sees inside it.
- A product save re-derives its system roles: the deployment role
  `sys:{product}` (full ceiling) and, for every assigned tenant,
  `{tenant}:sys:{product}` (ceiling minus platform-only menus); the role of a
  tenant no longer assigned to the product is withdrawn. The product's
  **business** roles keep their operator configuration and only lose menu ids
  outside the new ceiling.
- `apps/forge-admin/products.toml` ships `platform.console`, `tenant.admin` and
  `commerce.suite`; the registry inserts them into an empty store and
  `ProductSeeder` adds only missing ids, so operator edits survive.

## Context

**At decision time (pre-W1b/W2)** Forge composed one product host from a flat
Module table. `Module` was the only composition unit, so the system could not
tell a sellable product subject from a capability that only made sense inside
one. The problems then visible in code (since repaired by this ADR's waves):

- `forge-module-mall` compiled against `forge-module-distribution-api` and called
  distribution synchronously from payment settlement; a distribution failure was
  reported as a payment failure.
- `forge-module-distribution` declared no `requires`, so a profile could enable it
  without mall, while its menu was a top-level sibling of mall.
- `forge_assembly::ModuleContributions` held
  `Vec<Arc<dyn DistributionHook>>`, so the framework aggregate knew a business
  hosted-module type.
- `orders` shipped in the Admin product profile and registered a second payment
  settlement sink, so "order paid" had two owners.

Operators also need application-level access: one admin user may be granted one
or more applications, log in, pick an application when more than one is
available, and see only that application's menus. This is an authorization
scope, not runtime module loading: Cargo features, Profile and Bundle still
decide what is compiled and started (ADR-021, ADR-025). The kernel already uses
`ProcessRole` for process shape, so the product identity field must not be
called `role`.

## Decision

### 1. Module kind is subordinate descriptor metadata

Add to `ModuleDescriptor`:

```rust
pub enum ModuleKind { Platform, App, Hosted, Internal }

pub module_kind: ModuleKind,
pub hosts: Vec<ModuleId>,
```

- `ModuleKind` is subordinate metadata on a Module, like Capability metadata in
  ADR-022. It is not a sixth top-level noun.
- `module_kind` (not `role`) avoids collision with `ProcessRole`
  (`crates/kernel/forge-kernel/src/runtime/role.rs`).
- `hosts` is non-empty only for `Hosted`; every other kind leaves it empty.
- `ModuleDescriptor::new` defaults to `Internal`, so an unannotated module is
  never advertised as a product.
- `ShellPack` (see §4.4) is a navigation / route-allowlist **projection**, not a
  Capability contract and not an ADR-021 top-level noun.

Semantics:

| Kind | Meaning |
|------|---------|
| Platform | Infrastructure and cross-cutting capability. Its Admin surfaces belong to the built-in platform application. Never depends on App or Hosted. |
| App | Product subject. Independently enableable with its platform closure. Owns application scope (menus via owner, routes, data) and an `ApplicationSurface` for picker metadata — not a navigation menu shell. |
| Hosted | Cannot be enabled without at least one enabled host. Hosts may be App or Platform; a Hosted module is never a host, so Hosted→Hosted chains cannot exist. |
| Internal | Samples, tracers, process-role modules. Never in the application catalog and never grantable as an application; any profile may enable it explicitly (worker/health are process roles, case-analysis is an optional tracer). |

> **Revised by the 2026-12-17 amendment (end of this ADR):** a Hosted declares
> 1..N hosts (Hosted→Hosted rejected), and Hosted owner menus are
> capability-owned (`app_key = None`) instead of resolving to one host app.

### 2. Enablement, dependency direction, and contracts

Rules, with the failure point in parentheses:

| Rule | Statement |
|------|-----------|
| R1 | Descriptor: a Hosted has hosts; every other kind has none; a host is not self. (`ModuleDescriptor::validate`) |
| R2 | Compose: an enabled Hosted needs at least one enabled host. (`HostedHostMissing`) |
| R3 | Compose: a Hosted host must be an enabled App or Platform module; a Hosted is never a host, so Hosted→Hosted chains and cycles cannot exist. (`HostedHostMissing` / `HostedChainBroken`) |
| R4 | App to Hosted is optional only. An App crate must not compile against a Hosted crate or its `-api` crate. (enforced by `scripts/check-dep-edges.ps1`) |
| R5 | Platform must not depend on App or Hosted, in descriptors or Cargo edges. (static check) |
| R6 | App to Platform and App to App required dependencies are allowed. Platform is never a required dependency target of App or Hosted. (descriptor check) |
| R7 | Internal modules never appear in the application catalog and cannot be granted as applications; profile enablement is explicit. (catalog, app catalog; not a compose rejection) |
| R8 | A Hosted menu is capability-owned: its resolved `app_key` is `None` (never one host app key), so it may be top-level or nested under any menu whose application is one of its declared host apps. A parent/child pair agrees when both resolve to the same application, when the Hosted side declares the other side's app as a host, or when two Hosted seeds share a host app. A `control` Hosted menu requires the platform host. (host assembly: `menu_app_validate.rs`; saved rows: `menu_validate.rs`. The earlier "resolved app_key via owner → first resolvable host" wording is superseded by the 2026-12-17 amendment below.) |

R3 and R8 above already state the 2026-12-17 amendment's form; the amendment
below is the authority if they ever diverge.

Hosted activation order uses `optionally_depends_on(host)`: it orders activation
without auto-enabling the host. Host absence is rejected by R2/R3, not silently
repaired.

Contracts for host interaction are owned by the application side or a neutral
contract crate; hosted modules consume them. Mall provides extension-point seams
`commerce.order_settled` and `commerce.order_refunded` (replacing the unused
module-level `commerce` seam) and publishes the corresponding outbox events.
Distribution requires both seams and consumes the events in its own job.
Distribution never writes into mall's settlement path; a failed accrual stays
in distribution's ledger and retries there.

Distribution product/order concepts are projections over mall data: mall owns
products and orders; distribution owns rules and the commission ledger keyed by
ids. Product-level commission configuration lives in `distribution_catalog_rule`
keyed by `(tenant_id, source_module, subject_kind, subject_id)`; settlement lines
accrue per SKU with `sku → product → tenant` resolution, and its Admin surface
(the catalog tab and order projections) is mounted under the mall application.

### 3. Framework neutrality

`ModuleContributions::distribution_hooks` is deleted. Distribution installs its
own default commission hook during register. If a third-party hosted module later needs
to adjust commission, it registers through distribution's own host-wired
registry (the payment resolver/sink pattern), never through the framework
aggregate. No compatibility shim is kept.

### 4. Application access scope

> **Partially superseded 2026-12-17** (see the amendment above): the
> `forge_user_apps` grant model, the application picker, the platform-operator
> exception and the `app_selection_required` contract below describe the
> previous session scope. Still current: `forge.app.*` keys are derived from the
> boot catalog, menus associate to an application through
> `resolve_menu_app_key`, and permission codes stay global.

- `app_key` uses the `forge.app.*` namespace. Real applications derive it from
  their module id (`forge.module.mall` to `forge.app.mall`); the built-in
  platform application is `forge.app.platform`. Keys are derived from the boot
  catalog; there is no application table.
- Navigation menus are **not** application shells: menu ids must not use the
  `forge.app.*` prefix. Each App (and platform via `forge.module.system`)
  contributes an `ApplicationSurface` (title / icon / sort / `home_path`) for
  the picker. Menu rows associate to an application through
  `resolve_menu_app_key` (owner → app_key, with ancestor fallback for
  admin-created rows that have no owner). `forge.host.*` owners map to the
  platform application. The legacy `business` directory is retired.
- **Superseded 2026-12-17:** grants lived in the system module as
  `forge_user_apps` with explicit `scope`
  (`deployment | tenant`) and nullable `tenant_id` (NULL iff deployment; never
  an empty-string sentinel), unique on `(scope, tenant_id, user_id, app_key)`.
  Effective tenant comes from the ADR-031 session binding, not a request
  header. Resolution is deployment grants ∪ tenant grants for the bound
  tenant. `is_platform_admin` implicitly holds every enabled application
  (no separate “super role” grant row).
- **Superseded 2026-12-17:** app binding was validated against the effective
  tenant on every request. A
  tenant switch that drops the grant returns `app_selection_required` with the
  application list for the new tenant and the client re-picks.
  `POST /admin/session/app` rotates the session id/token and requires the same
  Origin/Referer checks as other admin writes (parity with ADR-031 tenant
  switch). A `TenantBinding::Global` session cannot bind a business application.
- Multi-tenancy follows ADR-031: every App isolates data at persistence
  boundaries through `ModuleContext.tenant` / `RecordScope`, and grants/settings
  resolve against the effective tenant with global rows as the fallback. This
  ADR does not restate the tenant model.
- **Superseded 2026-12-17:** after login the client received the granted
  applications and each
  application's home path from `ApplicationSurface`. If `ui.multi_app.enabled`
  is false, the session binds the single business application grant;
  platform-only users bind the platform application; more than one business
  grant fails login loudly. If it is true, one grant binds directly and
  multiple grants show the picker. Zero grants always reject login.
  Today the picker lists **products** and carries their `ApplicationSurface`
  home paths.
- Login, the picker and the switcher navigate to the surface `home_path`, never
  to the platform-only `/dashboard` unless the platform application is bound.
- Menu queries are filtered by the bound product's applications via
  `resolve_menu_app_key`. Pack includes project foreign menus under synthetic
  `shell.embed.*` directories (see §4.4); empty synthetic dirs are dropped after
  RBAC. Admin route ownership is default-deny (see §4.3).
- **Superseded 2026-12-17:** the platform operator exception — when
  `is_platform_admin` is true, login
  binds `forge.app.platform` without a picker; menu trees skip application
  filtering (RBAC / role `menu_ids` still apply); Admin `app_scope` checks are
  waived. Ordinary users keep picker + per-app menus + route scope.
  Now every actor, super administrator included, enters through a product; the
  super administrator's candidate set is simply the whole catalog.
- Permission codes stay global. The product (its application set) is an outer
  gate, not a replacement for RBAC. Grant changes bump the existing permission
  version so stale sessions re-resolve.
- **Superseded 2026-12-17:** deep links carried an application hint and a
  mismatch redirected to the picker; unbound application-scoped APIs returned
  `403 app_selection_required` with the application list. Today the hint is the
  product (`product_selection_required` / `product_scope_denied`).
- **Superseded 2026-12-17:** the migration default for existing users was the
  platform application only, with business applications granted explicitly
  (W3). There is no grant row to migrate; the entry set is derived from roles.

### 4.3 Admin route scope (default deny)

Every protected `/admin/*` route must be owned by a module-declared
`AdminRouteScope`. Boot fails when a route has no owner. The request layer
allows a path only when it is global or segment-matches
`AppShellIndex[bound].allowed_route_prefixes` (own + hosted + included packs).
`/admin/app-catalog` is platform-scoped through the host scope, not global.

### 4.4 Shell packs

Apps may include `ShellPack` slices (`identity.staff`, `dict.shared`,
`content.editorial`). Packs are projections: menu ownership and route ownership
stay with the provider. Hosted modules are never pack providers.
`ApplicationSurface.includes` lists required / optional pack ids; the host
builds `AppShellIndex` at boot (fail closed on missing required packs, foreign
menus/prefixes, or synthetic id collisions). A product may disable optional
packs per application (`Product.includes`); required packs cannot be disabled.
Effective shells are resolved per tenant from its product assignments and cached
briefly; assignment changes invalidate the cache and revoke sessions.

### 4.5 Product entitlement (tenant)

A `Product` is `apps` (its application set: `forge.app.*` keys, and it may
include the platform application), `includes` (optional shell packs narrowed per
application), `features` (Hosted module ids) and `capability_menu_ids` (the
explicit menu ceiling). `apps/forge-admin/products.toml` ships the seed products
(insert-missing only); the DB (`forge_products` / `forge_product_apps` /
`forge_product_includes` / `forge_product_features` /
`forge_product_capability_menus`) is the runtime authority,
managed at `/admin/product-catalog`. A monotonic catalog version is bumped and
`NOTIFY forge_product_catalog` fired in every product write; instances reload
their snapshot and derived shell/feature caches immediately. A 5s version poll
remains as a safety net if LISTEN reconnects. A tenant carries one or more product instances
(`forge_tenant_product_instances`, stable `tenant_product_id`, soft-uninstalled
on unassign; amended 2026-12-18); effective app access is the tenant's active
product application set (the 2026-12-17 amendment removed the user-grant
intersection).
Single-tenant mode entitles every catalog app
and uses each application's base shell. Deleting an assigned product fails
closed (`product_in_use`); changing a product's `apps` / `features` /
`capability_menu_ids` / `includes` re-clamps every tenant's role menu grants to
the new ceiling (Owner roles are runtime-computed and never rewritten) and
revokes the affected members' sessions. Products do not grant permission
codes and do not change shell composition. Changing a tenant's product
re-clamps that tenant's role grants to its new ceiling and revokes the affected
accounts' sessions.

> **Superseded:** the earlier "business `app_key`s" / "optional menu ceiling"
> wording is the current `apps` / `capability_menu_ids`, and the product-scoped
> `sys:{product}` system-role re-derivation named by the 2026-12-17 amendment
> was itself removed by ADR-031's control-plane reset — product changes only
> clamp tenant role grants.

### 4.6 Hosted features are product-installable

Hosted modules still require deployment enablement (Profile/Bundle), and each
Hosted module declares 1..N hosts that must be App/Platform modules: zero hosts,
self-hosting and Hosted→Hosted chains are rejected (corrected by the 2026-12-17
amendment at the end of this ADR).
Products install Hosted features via `Product.features`; validation requires the
feature to be enabled and its **host app to be in the same product**. Tenant
entitlement is the union of product features, intersected with the host app's
entitlement. One feature source gates every surface:

- Admin menus/routes: Hosted menus and route prefixes are only projected when the
  feature is installed (shell resolver + hosted prefixes);
- Member routes: distribution member endpoints are behind a feature layer;
- Jobs/outbox: distribution accrual/reversal jobs check the feature and no-op
  when disabled.

Uninstall is soft: removing the feature hides menus/routes, denies member calls,
skips jobs, and keeps data for reinstall. Removing the host app from a product
without removing the feature fails product validation (no orphans).

### 5. Settings surface

`forge-module-settings` (Platform, base bundle) owns the only settings surface
and cache (MT2 cutover). `system` no longer owns params:

- one table `forge_settings` with `scope`
  (`deployment|tenant|tenant_product`, amended 2026-12-18), scope-checked
  `tenant_id` / `tenant_product_id`, value jsonb, and CHECK/unique as in
  ADR-031. `forge_params`, its `ConfigStore` params methods, `/admin/params`,
  `system.param.*` codes and the old page are deleted, not mirrored or aliased.
- the module owns storage, cache revision, typed key registry, Admin route,
  menu and permission ownership. System keeps only the dictionary revision; the
  two revisions do not share a counter.
- routes move to `/admin/settings`; write ACL is
  `settings.deployment.write` (platform), `settings.tenant.write` (tenant admin)
  or `settings.product.write` (product instance). The typed registry rejects
  unregistered keys.
- typed keys declare `deployment | tenant | tenant_product` scope; `ui.multi_app.enabled` is
  deployment-scoped and is the only key W3 consumes. Modules register keys
  through a fixed `SettingsKeyContribution` slot on `ModuleContributions`
  (`key` as `{owner}.{area}.{name}`, type, scope, default, group,
  `title_i18n`, optional description/validator). They must not create private
  config tables or write `forge_settings` directly. Settings writes are
  audited; revision authority is DB-backed for multi-replica hosts. MT2 owns
  the table, service and page; W3 does not create a second settings surface.
- settings carry only runtime product switches; deployment facts stay in
  profile, environment or Cargo features.

### 6. Removals

- `forge-module-orders` is deleted in W1b, not demoted. It is sample-only and
  registers a second payment settlement source; the surface is small enough for
  a mechanical removal now.
- `forge-module-affiliate` is deleted in W1b. It has no described product and no
  users. Its runtime dependency was `distribution-api` only (
  `forge-module-distribution` was a dev-dependency); removal still clears the
  Hosted chain and the hook slot.
- `distribution_hooks` slot is deleted (section 3).

No compatibility shims are kept for any of these.

### 7. Rollout

Implemented in the 2026-12-14 W1a–W4 program; the implementation plans and
specs written for it are execution history, not normative. No compatibility
shims were kept.

## Consequences

- Product identity is explicit; compose rejects standalone Hosted modules; the
  application picker is an authorization feature, not dynamic loading.
- Mall no longer mentions distribution, and a distribution failure cannot fail a
  paid order.
- Removing orders and affiliate touches seeds, OpenAPI, admin schema and tests;
  W1b must regenerate artifacts and migrate tests in one change.
- Grants and settings are tenant-aware in both modes. `single` pins `default`
  and runs the same schema and code path; the mode only changes tenant
  resolution and pickers, never column presence.
- MT2 adds the single `forge-module-settings` surface (contribution metadata,
  write ACL, audit, DB revision); W3 consumes one key and adds no settings
  code. The application scope is the only new auth dimension. Permission codes
  are unchanged for modules; `system.param.*` is removed with the old params
  surface.
- STANDARDS wording must distinguish the banned `plugins/` packaging worldview
  from the `Hosted` module kind. ADR-021 is amended.
- A single grant skips the picker; with the switch off each user must hold at
  most one business application grant.
- **2026-12-17:** the product, not the application, is the only new
  authorization dimension; a single candidate product skips the picker, several
  require one, and zero fail login. `ui.multi_app.enabled` no longer selects the
  binding.

## Amendment 2026-12-17: Hosted multi-host and three-shell login

- A **Hosted** module declares 1..N host modules (`hosts`): platform modules
  and/or consuming App modules. Zero hosts, self-hosting and Hosted→Hosted
  chains are rejected. `HostedFeatures` stores `host module -> host apps` as a
  multi-value mapping; Hosted owner menus belong to the Hosted module itself
  (`app_key = None`, capability surface).
- Login no longer forces a product picker: deployment identity enters
  `control` with no product, tenant identity enters `tenant_base` by default
  and enters a product only through an explicit switch after `can_enter`.
- Product fields are only `apps`, `features` (Hosted module ids) and
  `capability_menu_ids`; `menu_mode`, `menu_scope` and `capability_packs` are
  removed. The platform console is a compilation feature, not a product.
- Business capability connections are split into explicit `deployment`
  (platform self-use, control configuration), `tenant` (Hosted feature,
  tenant configuration) and `tenant_product` (one product instance) scopes
  with no cross-scope fallback; system transactional channel
  (`system_channel.*`) stays control-only.

## References

- ADR-031 Foundational multi-tenancy
- ADR-021 Module / Bundle / Profile
- ADR-022 Contribution-carried contract metadata
- ADR-025 Rust native runtime boundaries
- ADR-027 Payment architecture
- ADR-028 RBAC role model
- ADR-029 Member authenticated route class
