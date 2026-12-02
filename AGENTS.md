# Agent guide (Forge)

Read **[`docs/STANDARDS.md`](docs/STANDARDS.md)** before changing product or extension code. It is the source of truth for layout, capabilities, extensions, authz, frontend, and migrations.

## Hard rules

- Core capability modules → `crates/capabilities/` (allowlist: system/task/storage). Optional extension infra → `crates/extensions/`. Host business/sample extensions → `apps/forge-admin/extensions/`. Root/`crates`/`apps` `plugins/` paths are forbidden.
- Assemble modules + extensions only in `apps/forge-admin/server`.
- Prefer conventions + AI-authored code; do not revive `forge generate` / wire-markers. `forge new app` is optional host scaffold only.
- Do not add: homegrown Admin SPA, Temporal History embed, mini Langfuse, mini ORM, second HTTP framework. Template shells under `apps/forge-admin/web-*` keep layout/registry only and depend on `packages/admin-{spec,core,react,vue}`; no cross-app imports and no local `src/admin-core` / `src/admin-vue` duplicates.
- Run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1` after structural changes.

## Product

- Host package: `forge-admin-server` (bin `forge-admin`)
- UIs: five shells on `:5180-:5184` — Ant Design Pro (`web`, default), shadcn-admin, vben, soybean, TailAdmin — see `docs/FRONTENDS.md`
- Sample business extension features: `orders` + `crm` (default on)

## Docs map

| Doc | Use |
|-----|-----|
| `docs/FRONTENDS.md` | Five shells + shared Admin SDK, ports, e2e |
| `docs/STANDARDS.md` | Norms (this project’s “how”) |
| `docs/ARCHITECTURE.md` | One-page map |
| `docs/ROADMAP.md` | Priorities |
| `docs/STABILITY.md` | API grades |
| `docs/archive/` | Historical research only |
