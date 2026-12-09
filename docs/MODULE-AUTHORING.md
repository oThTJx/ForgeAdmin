# Module authoring guide

Normative vocabulary and ownership: [`STANDARDS.md`](STANDARDS.md) §0–2.
Shape selection: [`AUTHORING.md`](AUTHORING.md).
This guide covers implementation patterns only.

How to add a first-class Module under `crates/modules/forge-module-*`.

## Checklist

1. **Descriptor** — `ModuleDescriptor` with `forge.module.*` id, semver
   `version`, Seam `provides`/`requires`, and `depends_on` / contract ranges.
2. **Contract crate** — cross-module surface lives in `forge-module-<name>-api`
   only. Consumers depend on `-api`, never the provider impl crate.

### Example: `forge-module-system-api`

Cross-boundary MFA/session DTOs live in `forge-module-system-api`.
The Admin host may depend on that crate for DI types while still linking
`forge-module-system` for `Module` registration. Other modules must not
import `forge-module-system` impl (ADR-023 / `check-dep-edges`).

3. **Calls** — every cross-module entry takes `&ModuleContext` first; classify
   as Query / Command / Event; Commands are idempotent; provider owns the TX.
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
7. **Migrations** — `MigrationContribution` fragments with namespaced
   `(module_id, local_version)`; never edit frozen host ledger SQL.
8. **Admin** — `AdminResourceContribution` + provider + permissions/menus;
   optional `UiSlotContribution` for cross-module UI mounts.
9. **UI** — pages under `apps/forge-admin/web/src/admin/modules/<name>/`;
   `component_key` enters the generated `registry.tsx` only when the active
   schema lists the resource. Slots via `<SlotRenderer slot="…" />`.
10. **Tests** — unit tests for contract/idempotency/hooks; strip markers for
    resource/route/table/component; slot presence gated by feature.
11. **Strip** — `modules.toml` feature row; host Cargo feature; profile enable
    fail-closed; run `scripts/check-strip-matrix.ps1`.
12. **Capability matrix** — declare which platform surfaces you need:
    identity / org / authz / audit / files / jobs / events / workflow /
    search / analytics / observability.

`modules.toml` lists inventory only (`id`, `crate`, `api`, `descriptor`,
`contract_version`, `feature`, optional `build`). Do **not** put runtime
`requires` there — dependencies and Seams belong on `ModuleDescriptor`.

## Boundaries

- `forge-module-*` may depend on platform crates and other modules' `-api` only.
- `scripts/check-dep-edges.ps1 -Fixture bad-module-dep` proves impl→impl edges fail.
- Do not revive `crates/capabilities/`, Extension*, or root `packages/` UI SDKs.
- **Ecosystem proofs** (`distribution` / `mall` / `affiliate`) demonstrate
  Capability + hooks + strip; they may use in-memory stores. Do not treat them
  as default Admin CRUD product modules unless you add PG providers, Bundle
  enablement, and schema/registry coverage.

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
