# Agent guide (Forge)

Read **[`docs/STANDARDS.md`](docs/STANDARDS.md)** before changing product or plugin code. It is the source of truth for layout, plugins, authz, frontend, and migrations.

## Hard rules

- Business plugins → repo-root `plugins/`. Product builtins → `apps/forge-admin/plugins/`. Contract only → `crates/plugins/forge-plugin-api`.
- Assemble plugins only in `apps/forge-admin/server`.
- Prefer conventions + AI-authored code; do not revive `forge generate` / wire-markers. `forge new app` is optional host scaffold only.
- Do not add: homegrown Admin SPA, Temporal History embed, mini Langfuse, mini ORM, second HTTP framework.
- Run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1` after structural changes.

## Product

- Host package: `forge-admin-server` (bin `forge-admin`)
- UI: `apps/forge-admin/web` (Refine + Ant Design), port `:5180`
- Sample business plugin features: `orders` + `crm` (default on)

## Docs map

| Doc | Use |
|-----|-----|
| `docs/STANDARDS.md` | Norms (this project’s “how”) |
| `docs/ARCHITECTURE.md` | One-page map |
| `docs/ROADMAP.md` | Priorities |
| `docs/STABILITY.md` | API grades |
| `docs/archive/` | Historical research only |
