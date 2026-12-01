# Forge Admin — business / sample plugins

Plugins owned by this **host**. They are business features, not framework capabilities.

| Crate | Role |
|-------|------|
| `forge-plugin-orders` | Sample business plugin (safe to delete / disable) |
| `forge-plugin-crm` | Internal CRM (5 tables) — STANDARDS acceptance slice |

## Rules

1. Depend only on `crates/**` (kernel, runtime, adapters, `forge-plugin-api`), never on `apps/forge-admin/server` or another business plugin unless unavoidable.
2. The host opts in via Cargo features / `.module(...)`; plugins never self-register.
3. Customer business should prefer a separate repo; keep this tree for in-repo samples and first-party host business.
4. Every `component_key` must be registered in **each** frontend shell (`apps/forge-admin/web*/src/.../registry.*`).

## Add a business plugin

```text
apps/forge-admin/plugins/forge-plugin-<name>/
```

1. Implement `Module` and merge into `AdminPluginBag` via `merge_admin_bag`.
2. Add the path to root `Cargo.toml` `[workspace].members` / `[workspace.dependencies]` and opt the host in.
3. Register the page in every shell you ship.
