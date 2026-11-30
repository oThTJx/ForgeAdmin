# Plugins

Compile-time contributions merged into the Admin host via `forge-plugin-api::AdminPluginBag`.

| Crate | Role |
|-------|------|
| `forge-plugin-api` | Merge bag + menu/migration contracts |
| `forge-plugin-system` | Users / roles / menus / sessions / audit (required) |
| `forge-plugin-task` | Jobs UI + schedules |
| `forge-plugin-storage` | Local file manager |
| `forge-plugin-orders` | Sample business plugin |

New business plugins belong here (`forge-plugin-<name>`), then get wired in `apps/forge-admin/server`.
