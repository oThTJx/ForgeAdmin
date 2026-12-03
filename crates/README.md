# Crates layout

| Directory | Role |
|-----------|------|
| `kernel/` | `forge-kernel` — DI, module graph, lifecycle, config, context (no I/O) |
| `contracts/` | `forge-contracts` — semver-versioned public platform contracts |
| `runtime/` | Domain capabilities: web, data, auth, admin-runtime, jobs, agent, obs |
| `adapters/` | Concrete drivers (`forge-web-axum`, `forge-data-postgres`) |
| `capabilities/` | **First-party core modules** — `forge-module-system`, `task`, `storage` |
| `extensions/` | Optional extension infra — `forge-extension-api`, `forge-extension-host` |
| `umbrella/` | `forge` feature-gated re-exports for consumers |
| `tools/` | Optional `forge new app` scaffold (`forge-cli`; no codegen wizard) |

Product host + 5 self-contained UIs: `apps/forge-admin/`.  
Host business / sample extensions: `apps/forge-admin/extensions/`.  
Core capability modules: `crates/capabilities/` (allowlist; business extensions never here).  
`plugins/` trees are forbidden.
