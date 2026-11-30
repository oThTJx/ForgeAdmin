# Crates layout

| Directory | Role |
|-----------|------|
| `kernel/` | `forge-kernel` — DI, module graph, lifecycle, config, context (no I/O) |
| `runtime/` | Domain capabilities: web, data, auth, admin-runtime, jobs, agent, obs |
| `adapters/` | Concrete drivers (`forge-web-axum`, `forge-data-postgres`) |
| `plugins/` | Compile-time Admin plugins + `forge-plugin-api` contract |
| `umbrella/` | `forge` feature-gated re-exports for consumers |
| `tools/` | CLI / scaffolding (`forge-cli`) |

Product host (API + UI) lives in `apps/forge-admin/`, not here.
