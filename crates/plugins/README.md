# Plugin contract + first-party core plugins

`crates/plugins` holds the reusable plugin **contract** and the **core capabilities** of the Forge Admin base. It never holds host-specific business code.

| Crate | Role | Allowed? |
|-------|------|----------|
| `forge-plugin-api` | `AdminPluginBag`, menu/migration contribution contracts | always |
| `forge-plugin-system` | Users / roles / menus / depts / dicts / params / sessions / audit | core allowlist |
| `forge-plugin-task` | Jobs UI + schedules | core allowlist |
| `forge-plugin-storage` | Local file manager | core allowlist |

## Rules

1. Core plugins may depend on `crates/**` (kernel / runtime / auth / jobs / adapters), never on `apps/**`.
2. Business, customer, or sample plugins must **not** live here; put them in `apps/<host>/plugins/` or a separate repo. `scripts/check-standards.ps1` enforces the allowlist.
3. Hosts assemble core + business plugins only from their `server` crate.
