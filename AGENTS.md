# Agent guide (Forge)

Read **[`docs/STANDARDS.md`](docs/STANDARDS.md)** before changing product or extension code. It is the source of truth for layout, capabilities, extensions, authz, frontend, and migrations.

## Hard rules

- Core capability modules → `crates/capabilities/` (allowlist: system/task/storage). Optional extension infra → `crates/extensions/`. Host business/sample extensions → `apps/forge-admin/extensions/`. Root/`crates`/`apps` `plugins/` paths are forbidden.
- Assemble modules + extensions only in `apps/forge-admin/server`.
- Prefer conventions + AI-authored code; do not revive `forge generate` / wire-markers. `forge new app` is optional host scaffold only.
- `apps/forge-admin` is the product: `server` + `extensions` + single `web` (Ant Design Pro). Frontend layers live in `web/src/spec` and `web/src/admin`; do not recreate root `packages/` or multi-shell `web-*`.
- Do not add: homegrown second Admin SPA, Temporal History embed, mini Langfuse, mini ORM, second HTTP framework.
- Run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1` after structural changes.

## Product

- Host package: `forge-admin-server` (bin `forge-admin`)
- UI: Ant Design Pro at `apps/forge-admin/web` (`:5180`) — see `docs/FRONTENDS.md`
- Sample business extension features: `orders` + `crm` (default on)

## Docs map

| Doc | Use |
|-----|-----|
| `docs/FRONTENDS.md` | Product web layout, ports, e2e |
| `docs/STANDARDS.md` | Norms (this project’s “how”) |
| `docs/ARCHITECTURE.md` | One-page map |
| `docs/ROADMAP.md` | Priorities |
| `docs/STABILITY.md` | API grades |
| `docs/archive/` | Historical research only |
