# Forge Admin — product plugins

First-party capabilities compiled into the Admin product. They are **not** framework crates.

| Crate | Role |
|-------|------|
| `forge-plugin-system` | Users / roles / menus / depts / dicts / sessions / audit (required) |
| `forge-plugin-task` | Jobs UI + schedules |
| `forge-plugin-storage` | Local file manager |

Wire them only from `apps/forge-admin/server` (assemble point).

Business plugins do **not** belong here — use repo-root [`plugins/`](../../../plugins/README.md).
