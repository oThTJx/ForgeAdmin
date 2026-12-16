---
audience: developer
status: active
title: Crates layout
---

# Crates layout

| Directory | Role |
|-----------|------|
| `kernel/` | `forge-kernel` — DI, module graph, lifecycle, config, context (no I/O) |
| `contracts/` | `forge-contracts` — semver-versioned public platform contracts |
| `runtime/` | Domain capabilities: web, data, auth, admin-runtime, jobs, agent, obs |
| `adapters/` | Concrete drivers (`forge-web-axum`, `forge-data-postgres`) |
| `modules/` | First-class Modules: `forge-module-system`, `task`, `storage`, `orders`, `crm` |
| `compose/` | Bundle/Profile resolution and seam preflight |
| `umbrella/` | `forge` feature-gated re-exports for consumers |
| `tools/` | Optional `forge new app` scaffold (`forge-cli`; no codegen wizard) |

Product host + single SPA: `apps/forge-admin/`. Non-Admin profiles: `apps/api-minimal/`
and `apps/worker/`. Legacy `plugins/`, `extensions/`, and `capabilities/` trees are forbidden.
