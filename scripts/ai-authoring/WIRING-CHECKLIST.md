# AI author wiring checklist

Use with [`docs/AUTHORING.md`](../../docs/AUTHORING.md) and
[`docs/MODULE-AUTHORING.md`](../../docs/MODULE-AUTHORING.md). No `forge generate`.

## Every new Module (fail closed)

1. `crates/modules/<kind>/forge-module-<name>/` — `<kind>` = `module_kind`; Cargo name = leaf directory; id `forge.module.*`
2. Optional `-api` crate when another Module must call across the seam
3. Root `modules.toml` row (core / samples / ecosystem / profile)
4. Workspace `Cargo.toml` member + host `Cargo.toml` feature (feature only trims size)
5. `catalog::link_compiled_modules` / `describe` uses real `Module::descriptor`
6. Bundle `bundles/*.bundle.toml` + Profile enable (`apps/*/profile.toml`)
7. Contributions only: Permission / Menu / Router / AdminResource / ResourceProvider /
   Migration / JobHandler / **CapabilityContribution**
8. If Admin UI: `component_key` + i18n + `apps/forge-admin/web` registry after
   `export-admin-schema` + `generate-admin-spec.mjs`
9. Tests: module unit + strip markers; run
   `powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario AllFixtures`

## Shape pick (one primary)

| Intent | Golden path |
|--------|-------------|
| CRUD resource | Sample `forge-module-crm`; fixture `dictionary-crud` |
| Command (no table) | Live payment/refund capabilities; fixture `refund-approval` (Destructive + approval) |
| Job | `forge-module-task` / messaging `messaging.deliver` |
| Event consumer | Fixture `event-consumer` (`event_id` dedupe / at-least-once) |
| Email channel | Host `FORGE_SMTP_*` → `forge-messaging-smtp`; else log transport |
| Tenant isolation | [`docs/ops/MULTI-TENANCY.md`](../../docs/ops/MULTI-TENANCY.md) |
| Enterprise auth | `GET /admin/security/status` · [`docs/ops/ENTERPRISE-AUTH.md`](../../docs/ops/ENTERPRISE-AUTH.md) |

## Capability catalog

- Modules contribute `CapabilityContribution` (descriptor **and** invoker).
- Host runs `preflight_capabilities` after Contributions, before migrations.
- Discover: `cargo run -p forge-cli -- inspect --json` (`capabilities` array).
- Assistant/Agent tools must project catalog bindings — never a parallel ToolSpec.

## Reject in review

- Legacy `/admin/notifications*` or dual SharedNotifications bridges
- Descriptor-only “capabilities” without bindings
- Second HTTP DI graph / God Assembler growth
- Treating `distribution` / `mall` / `affiliate` as default vertical product packs
