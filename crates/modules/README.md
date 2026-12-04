# Modules

First-class Forge modules (`forge.module.*`). Hosts assemble them via Profile → Bundle → `ModuleApp`.

| Crate (Cargo name) | Path | Module id | Role |
|--------------------|------|-----------|------|
| `forge-module-system` | `crates/modules/forge-module-system` | `forge.module.system` | Auth, catalog, menus, users |
| `forge-module-task` | `crates/modules/forge-module-task` | `forge.module.task` | Jobs / schedules |
| `forge-module-storage` | `crates/modules/forge-module-storage` | `forge.module.storage` | Object storage |
| `forge-module-orders` | `crates/modules/forge-module-orders` | `forge.module.orders` | Sample business |
| `forge-module-crm` | `crates/modules/forge-module-crm` | `forge.module.crm` | Sample CRM |

Contribute only via `Module::register` → Contribution slots. Do not export public
`menu_seeds` / `permission_codes` / `*routes` / `audit_resources` for host assembly.

Do not put product-only UI here. Do not revive `Extension*` or `plugins/`.
`forge-module-health` and `forge-module-worker` are the first-class Modules
used by the non-Admin Profiles.
