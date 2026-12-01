# Agent guide (Forge)

Read **[`docs/STANDARDS.md`](docs/STANDARDS.md)** before changing product or plugin code. It is the source of truth for layout, plugins, authz, frontend, and migrations.

## Hard rules

- Plugin contract + core capabilities → `crates/plugins/` (allowlist: api/system/task/storage). Host business/sample plugins → `apps/forge-admin/plugins/`. Root `plugins/` is forbidden.
- Assemble plugins only in `apps/forge-admin/server`.
- Prefer conventions + AI-authored code; do not revive `forge generate` / wire-markers. `forge new app` is optional host scaffold only.
- Do not add: homegrown Admin SPA, Temporal History embed, mini Langfuse, mini ORM, second HTTP framework. Template shells under `apps/forge-admin/web-*` are expected and **self-contained** (`src/admin-core`, Vue also `src/admin-vue`); no cross-app imports and no shared frontend workspace package.
- Run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1` after structural changes.

## Product

- Host package: `forge-admin-server` (bin `forge-admin`)
- UIs: five shells on `:5180-:5184` — Ant Design Pro (`web`, default), shadcn-admin, vben, soybean, TailAdmin — see `docs/FRONTENDS.md`
- Sample business plugin features: `orders` + `crm` (default on)

## Docs map

| Doc | Use |
|-----|-----|
| `docs/FRONTENDS.md` | Five self-contained shells, ports, e2e |
| `docs/STANDARDS.md` | Norms (this project’s “how”) |
| `docs/ARCHITECTURE.md` | One-page map |
| `docs/ROADMAP.md` | Priorities |
| `docs/STABILITY.md` | API grades |
| `docs/archive/` | Historical research only |
