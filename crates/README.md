# Crates layout

| Directory | Role |
|-----------|------|
| `kernel/` | `forge-kernel` — DI, module graph, lifecycle, config, context (no I/O) |
| `runtime/` | Domain capabilities: web, data, auth, admin-runtime, jobs, agent, obs |
| `adapters/` | Concrete drivers (`forge-web-axum`, `forge-data-postgres`) |
| `plugins/` | **Contract only** — `forge-plugin-api` |
| `umbrella/` | `forge` feature-gated re-exports for consumers |
| `tools/` | Optional `forge new app` scaffold (`forge-cli`; no codegen wizard) |

Product host + UI: `apps/forge-admin/`.  
Product built-in plugins: `apps/forge-admin/plugins/`.  
Business / sample plugins: repo-root `plugins/`.
