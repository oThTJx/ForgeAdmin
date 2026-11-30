# Plugin contract (framework)

Only the reusable plugin **API** lives under `crates/`.

| Crate | Role |
|-------|------|
| `forge-plugin-api` | `AdminPluginBag`, menu/migration contribution contracts |

## Where plugins actually go

| Kind | Location |
|------|----------|
| Product built-in (ships with Forge Admin) | `apps/forge-admin/plugins/` |
| Business / customer / sample | repo-root `plugins/` (or a separate repo) |

`crates/**` must not depend on `apps/**` or root `plugins/**`.
