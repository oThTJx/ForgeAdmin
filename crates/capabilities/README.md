# Core capability modules

First-party Forge Admin modules that ship as ordinary Kernel `Module`s:

| Crate | Module ID |
|-------|-----------|
| `forge-admin-system` | `forge.module.system` |
| `forge-admin-task` | `forge.module.task` |
| `forge-admin-storage` | `forge.module.storage` |

Rules:

- Do not depend on `forge-extension-api` or `forge-extension-host`.
- Export menus / permissions / routes via public functions; the host assembles them.
- Business features belong under `apps/<host>/extensions/`, not here.
