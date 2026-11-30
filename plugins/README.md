# Business & sample plugins

Extensions that are **not** part of the Forge framework and **not** required product builtins.

| Crate | Role |
|-------|------|
| `forge-plugin-orders` | Sample business plugin (safe to delete / disable) |
| `forge-plugin-crm` | Internal CRM (5 tables) — STANDARDS acceptance slice |

## Rules

1. Depend only on `crates/**` (kernel, runtime, adapters, `forge-plugin-api`).
2. Do not depend on `apps/forge-admin/server` or other business plugins unless necessary.
3. The product host opts in via Cargo features / `.module(...)` — plugins never self-register into a global registry.
4. Real customer business should prefer a **separate git repo** workspace member; keep this tree for in-repo samples and first-party business when you intentionally monorepo them.

## Add a business plugin

```text
plugins/forge-plugin-<name>/
```

1. Implement `Module`, merge into `AdminPluginBag` via `merge_admin_bag`.
2. Add the path to root `Cargo.toml` `[workspace].members` and `[workspace.dependencies]`.
3. Opt the host in: `apps/forge-admin/server` dependency + `.module(...)`.
4. Register frontend `component_key` in `apps/forge-admin/web/src/plugins/registry.tsx`.
