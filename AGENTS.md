# Agent guide (Forge)

Read **[`docs/STANDARDS.md`](docs/STANDARDS.md)** before changing product or module code. It is the source of truth for layout, modules, authz, frontend, and migrations. See also [`docs/ADR/021-module-bundle-profile.md`](docs/ADR/021-module-bundle-profile.md).

## Hard rules

- All first-class packages → `crates/modules/` (system/task/storage/orders/crm). Composition → `crates/compose/` + `bundles/`. Root/`crates`/`apps` `plugins/` and any `extensions/` trees are forbidden.
- Assemble modules only in thin Profile hosts under `apps/*` via `forge_compose` + `ModuleApp`.
- Prefer conventions + AI-authored code; do not revive `forge generate` / wire-markers. `forge new app` is optional host scaffold only.
- `apps/forge-admin` is the Admin profile: `server` + single `web` (Ant Design Pro). Frontend layers live in `web/src/spec` and `web/src/admin`.
- Additional profiles: `apps/api-minimal`, `apps/worker` — prove the base is not Admin-only.
- Do not add: Extension worldview, Temporal History embed, mini Langfuse, mini ORM, second HTTP framework, root `packages/`, multi-shell `web-*`.
- Run `powershell -File scripts/check-standards.ps1` and `powershell -File scripts/check-dep-edges.ps1` after structural changes.

## Product

- Host package: `forge-admin-server` (bin `forge-admin`)
- UI: Ant Design Pro at `apps/forge-admin/web` (`:5180`) — see `docs/FRONTENDS.md`
- Sample business modules: `orders` + `crm` (default on)

## Docs map

| Doc | Use |
|-----|-----|
| `docs/FRONTENDS.md` | Product web layout, ports, e2e |
| `docs/STANDARDS.md` | Norms (this project’s “how”) |
| `docs/ARCHITECTURE.md` | One-page map |
| `docs/ROADMAP.md` | Priorities |
| `docs/STABILITY.md` | API grades |
| `docs/archive/` | Historical research only |
