# Modules

First-class Forge modules (`forge.module.*`). Hosts assemble them via Profile → Bundle → `ModuleApp`.

| Crate (Cargo name) | Path | Module id | Role |
|--------------------|------|-----------|------|
| `forge-admin-system` | `crates/modules/forge-admin-system` | `forge.module.system` | Auth, catalog, menus, users |
| `forge-admin-task` | `crates/modules/forge-admin-task` | `forge.module.task` | Jobs / schedules |
| `forge-admin-storage` | `crates/modules/forge-admin-storage` | `forge.module.storage` | Object storage |
| `forge-admin-orders` | `crates/modules/forge-admin-orders` | `forge.module.orders` | Sample business |
| `forge-admin-crm` | `crates/modules/forge-admin-crm` | `forge.module.crm` | Sample CRM |

Contribute only via `Module::register` → Contribution slots. Do not export public
`menu_seeds` / `permission_codes` / `*routes` / `audit_resources` for host assembly.

Do not put product-only UI here. Do not revive `Extension*` or `plugins/`.
