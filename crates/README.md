# Crates layout

| Directory | Role |
|-----------|------|
| `kernel/` | `forge-kernel` — DI, module graph, lifecycle, config, context (no I/O) |
| `runtime/` | Domain capabilities: web, data, auth, admin-runtime, jobs, agent, obs |
| `adapters/` | Concrete drivers (`forge-web-axum`, `forge-data-postgres`) |
| `plugins/` | **Contract + first-party core plugins** — `forge-plugin-api`, `system`, `task`, `storage` |
| `umbrella/` | `forge` feature-gated re-exports for consumers |
| `tools/` | Optional `forge new app` scaffold (`forge-cli`; no codegen wizard) |

Product host + 5 self-contained UIs: `apps/forge-admin/`.  
Host business / sample plugins: `apps/forge-admin/plugins/`.  
Core capabilities: `crates/plugins/` (allowlist; business plugins never here).
