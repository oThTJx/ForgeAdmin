# Modules

First-class Forge modules (`forge.module.*`). Hosts assemble them via Profile → Bundle → `ModuleApp`.
`module_kind` / `hosts` live only on `ModuleDescriptor` (ADR-030); tooling reads them via
`cargo run -p forge-admin-server --bin export-module-catalog --all-features`.

| Crate (Cargo name) | Path | Module id | Kind | Notes |
|--------------------|------|-----------|------|-------|
| `forge-module-system` | `crates/modules/forge-module-system` | `forge.module.system` | Platform | Auth, catalog, menus, users |
| `forge-module-task` | `crates/modules/forge-module-task` | `forge.module.task` | Platform | Jobs / schedules |
| `forge-module-storage` | `crates/modules/forge-module-storage` | `forge.module.storage` | Platform | Object storage |
| `forge-module-messaging` | `crates/modules/forge-module-messaging` | `forge.module.messaging` | Platform | Messaging |
| `forge-module-integrations` | `crates/modules/forge-module-integrations` | `forge.module.integrations` | Platform | Integrations |
| `forge-module-payment` | `crates/modules/forge-module-payment` | `forge.module.payment` | Platform | Payment |
| `forge-module-ai` | `crates/modules/forge-module-ai` | `forge.module.ai` | Platform | Model gateway |
| `forge-module-assistant` | `crates/modules/forge-module-assistant` | `forge.module.assistant` | Platform | Operator/customer assistant |
| `forge-module-member` | `crates/modules/forge-module-member` | `forge.module.member` | Platform | C-end member identity |
| `forge-module-settings` | `crates/modules/forge-module-settings` | `forge.module.settings` | Platform | Typed settings |
| `forge-module-mall` | `crates/modules/forge-module-mall` | `forge.module.mall` | App | Commerce |
| `forge-module-mall-api` | `crates/modules/forge-module-mall-api` | (contract) | — | Mall event payloads / seams |
| `forge-module-cms` | `crates/modules/forge-module-cms` | `forge.module.cms` | App | Content |
| `forge-module-crm` | `crates/modules/forge-module-crm` | `forge.module.crm` | App | CRM |
| `forge-module-distribution` | `crates/modules/forge-module-distribution` | `forge.module.distribution` | Hosted | Host: `forge.module.mall` |
| `forge-module-health` | `crates/modules/forge-module-health` | `forge.module.health` | Internal | Non-Admin profile |
| `forge-module-worker` | `crates/modules/forge-module-worker` | `forge.module.worker` | Internal | Non-Admin profile |
| `forge-module-case-analysis` | `crates/modules/forge-module-case-analysis` | `forge.module.case_analysis` | Internal | Optional proof tracer |

Contribute only via `Module::register` → Contribution slots. Do not export public
`menu_seeds` / `permission_codes` / `*routes` / `audit_resources` for host assembly.

Do not put product-only UI here. Do not revive `Extension*` or `plugins/` /
`forge-plugin-*`. A `Hosted` **kind** is still a first-class Module under
`crates/modules/forge-module-*` (compile-time host requirement; not a package
tree).
