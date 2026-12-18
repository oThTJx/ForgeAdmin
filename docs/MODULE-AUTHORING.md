---
audience: developer
status: active
title: Module authoring guide
---

# Module authoring guide

Normative vocabulary and ownership: [`STANDARDS.md`](STANDARDS.md) §0–2.
Shape selection: [`AUTHORING.md`](AUTHORING.md).
This guide covers implementation patterns only.

How to add a first-class Module under `crates/modules/<kind>/forge-module-*`
(`<kind>` ∈ platform/app/hosted/internal).

## Checklist

1. **Descriptor** — `ModuleDescriptor` with `forge.module.*` id, semver
   `version`, Seam `provides`/`requires`, `depends_on` / contract ranges, and
   product `module_kind` / `hosts` (ADR-030). Default kind is `Internal`; set
   `Platform` / `App` / `Hosted` explicitly. Hosteds call `hosted_by([...])`.
2. **Contract crate** — cross-module surface lives in `forge-module-<name>-api`
   only. Consumers depend on `-api`, never the provider impl crate.
   Platform crates must not depend on App/Hosted crates (or their `-api`).

### Example: `forge-module-system-api`

Cross-boundary MFA/session DTOs live in `forge-module-system-api`.
The Admin host may depend on that crate for DI types while still linking
`forge-module-system` for `Module` registration. Other modules must not
import `forge-module-system` impl (ADR-023 / `check-dep-edges`).

3. **Calls** — every cross-module entry takes `&ModuleContext` first; classify
   as Query / Command / Event; Commands are idempotent; provider owns the TX.
   App persistence isolates by `ModuleContext.tenant` / `RecordScope`
   (ADR-031): `single` pins `default` on the same schema/code path.
4. **Hooks** — pure policy only (no DB/IO/clock). Escape hatch: event consumer
   or declared Module dependency.
5. **Capabilities** — register `CapabilityContribution` atomically
   (descriptor + invoker). No descriptor-only catalog path. Host
   `preflight_capabilities` runs after Contributions and before migrations;
   discover the sealed catalog with `cargo run -p forge-cli -- inspect --json`.
6. **Metrics / assistant tools** — annotate queryable metrics and tool
   projections when the Module exposes them (0.3+ analytics seam). AI I/O from
   other Modules uses `forge-module-ai-api::AiGateway` + RouteKey only (never
   depend on `forge-module-ai` impl or hard-code upstream models).
7. **Migrations** — SQL only, under `<module>/src/migrations/`:
   `0001_baseline.sql` is frozen v1; later changes append `NNNN_snake_name.sql`
   and register them with `MigrationFragment::new(version, name, include_str!(...))`
   in `migration_fragments()`. Never edit an applied version; destructive DDL
   ships one release later with a `-- contract:` note (expand-contract, ADR-033).
   Add `migrations = "migration_fragments"` to the `modules.toml` row (uniform
   module-root function name) and regenerate the registries with
   `node scripts/generate-module-registry.mjs`. Run
   `node scripts/check-migrations.mjs` and the empty-database gate.
8. **Admin** — `AdminResourceContribution` + provider + permissions/menus;
   optional `UiSlotContribution` for cross-module UI mounts. Every published
   permission code needs a menu or button node (see *Menus, buttons, and
   permissions* below); expose `contributed_permission_codes()` and
   `contributed_menu_seeds()` so the host fixtures and the cross-module coverage
   test can see them.
9. **UI** — pages under `apps/forge-admin/web/src/modules/<name>/`;
   `component_key` enters the generated `registry.ts` only when the active
   schema lists the resource. Slots via `<SlotRenderer slot="…" />`.
10. **Tests** — unit tests for contract/idempotency/side effects; strip markers
    for resource/route/table/component; slot presence gated by feature.
11. **Strip** — `modules.toml` feature row; host Cargo feature; profile enable
    fail-closed; run `scripts/check-strip-matrix.ps1`.

`modules.toml` lists inventory only (`id`, `crate`, `api`, `descriptor`,
`contract_version`, `feature`, optional `build`). Do **not** put runtime
`requires` there — dependencies and Seams belong on `ModuleDescriptor`.

## Menus, buttons, and permissions

Authorization is derived from menu/button nodes ([ADR-028](ADR/028-rbac-role-model.md)),
so a permission code that no node carries is unreachable for every role:

```rust
use forge_admin_runtime::{button_seed, i18n_map, MenuSeed};

pub fn contributed_menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    vec![
        // Page node carries the resource's `access` code.
        MenuSeed {
            id: "biz.orders".into(),
            parent_id: Some("business".into()),
            title: "订单".into(),
            title_i18n: i18n_map("订单", "Orders"),
            path: Some("/biz/orders".into()),
            component_key: Some("biz.orders".into()),
            permission: Some("orders.access".into()),
            menu_type: "menu".into(),
            sort: 10,
            owner_id: owner.into(),
            icon: Some("ri:shopping-cart-line".into()),
            surface: Some(forge_admin_runtime::MenuSurface::Capability),
            ..MenuSeed::default()
        },
        // One button per action code; id is `button:{permission}`.
        button_seed("biz.orders", "orders.create", "新建订单", "Create order", 1, owner, forge_admin_runtime::MenuSurface::Capability),
        button_seed("biz.orders", "orders.delete", "删除订单", "Delete order", 2, owner, forge_admin_runtime::MenuSurface::Capability),
    ]
}

pub fn contributed_permission_codes() -> Vec<String> {
    permission_codes().into_iter().map(str::to_string).collect()
}
```

Rules enforced by `menu_coverage` (system) and `rbac_menu_coverage` (all
modules, `--all-features`):

- every published code has at least one `menu`/`link`/`button` node;
- every node code is published by the owning Module (host-owned codes are
  allow-listed in the test);
- `dir` nodes carry no `permission`;
- `button` nodes sit under a `dir`/`menu`, are hidden, and carry no route fields.

Do not declare data scopes on `AdminResourceSpec` (`.scope(...)`): data range is a
role attribute (`data_scope`), and a resource only needs to declare the columns it
can scope by (`dept_id`, `owner_id`).

## Boundaries

- `forge-module-*` may depend on platform crates and other modules' `-api` only.
- `scripts/check-dep-edges.ps1 -Fixture bad-module-dep` proves impl→impl edges fail.
- Do not revive `crates/capabilities/`, Extension*, or root `packages/` UI SDKs.
- **Commerce** (`forge-module-mall`) is a product module with a Postgres store,
  Admin + member routes, permissions and a real page (see
  [`COMMERCE.md`](COMMERCE.md)). **Ecosystem proof** (`distribution`, a Hosted hosted by mall) demonstrates
  Seams + contributions + strip; do not treat them as default Admin CRUD product modules unless you
  add PG providers, Bundle enablement, and schema/registry coverage.

## Where project business goes

- **Default: a first-class Module** under `crates/modules/<kind>/forge-module-*`,
  registered in `modules.toml`, enabled through a Bundle/Profile and compiled
  by a host feature. Cross-module surface goes in the `-api` crate only.
  Pick `ModuleKind`: `App` (sellable product subject with its own app root),
  `Hosted` (needs a host App/Platform), `Internal` (project-only support).
- **`apps/*` is assembly only**: profile host wiring, router mounting, DTO
  adapters, web shell. Do not add domain tables, domain rules or module-style
  business logic to the host baseline or `apps/` sources.
- **Product-only UI/config** (no domain data of its own) may live in the host
  web app and host wiring, but its data still belongs to a Module.
- Host SQL baseline is reserved for platform concerns (identity, sessions,
  RBAC, jobs/outbox ledger). Business schemas ship with their Module migration.

## Host wiring

See also [`scripts/ai-authoring/WIRING-CHECKLIST.md`](../scripts/ai-authoring/WIRING-CHECKLIST.md).

1. Workspace member + `modules.toml` row + `node scripts/generate-module-registry.mjs`
2. Host feature + typed `HostServices` / `module_builds` adapter when needed
3. Bundle / profile enable (descriptor deps expanded by `resolve_with_catalog`)
4. Export schema (`export-admin-schema`) and regenerate web spec/registry
5. `check-modules` / `check-dep-edges` / `check-strip-matrix` / `check-admin-frontends`
6. Capability Command sample (no CRUD): enable `module-distribution` or copy
   `scripts/ai-authoring/fixtures/refund-approval` shape (Destructive + approval)

### Assistant Module (`forge.module.assistant`)

- Cargo: `--features module-assistant` (pulls `module-ai`).
- Profile: default Admin Profile does **not** enable the Module and does not
  carry `[assistant.*]`. Use `apps/forge-admin/profile.assistant.toml`
  (`bundles = ["base", "admin", "assistant"]`) or an explicit Module row.
- Descriptor depends on `forge.module.ai` and requires seam `ai.model_gateway`.
- Compiling the feature alone does not mount turn/KB routes.
- Interactive chat is turn/run based (`/admin/assistant/conversations/...`,
  `/admin/assistant/runs/...`) over `forge-agent::AgentDriver`. Do not add a
  second Agent loop, revive `/admin/assistant/chat`, or route chat through
  `forge-run`. Capability tools need strict schema documents + description.
