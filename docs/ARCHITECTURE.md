# Architecture（一页）

Forge = **可裁剪 Kernel** + **Module / Bundle / Profile 组合** + **薄 Profile 宿主**。

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Profiles: apps/{forge-admin,api-minimal,worker} + profile.toml         │
│ Bundles: bundles/*.bundle.toml                                         │
│ Modules: crates/modules/forge-module-{system,task,storage,orders,crm,│
│          health,worker}                                              │
│ Compose: crates/compose/forge-compose (resolve + seam preflight)       │
├──────────────┬──────────────┬──────────────────┬─────────────────────┤
│ forge-web    │ forge-auth   │ forge-admin-runtime │ forge-jobs         │
│ forge-data   │ forge-agent  │ forge-contracts     │ forge-obs / events │
│ forge-workflow (engine-neutral) + Temporal adapter (optional)          │
├──────────────┴──────────────┴─────────────────────┴───────────────────┤
│ Kernel: forge-kernel                                                   │
│   DI · lifecycle · Module · Contribution · Seam topo                   │
│   ModuleAppBuilder → ModuleRegistration → finish(Container)            │
├──────────────────────────────────────────────────────────────────────┤
│ Adapters: axum · postgres · oidc/saml · agent-rig · obs-langfuse(OTLP) │
│ Frontend: apps/forge-admin/web (src/spec → src/admin → UI)              │
│ examples/* = slices（非产品入口）                                      │
└──────────────────────────────────────────────────────────────────────┘
```

## Assembly chain (Admin)

```text
profile.toml + bundles
  → resolve_profile + require_feature + preflight_seams(catalog=Module.descriptor)
  → ModuleAppBuilder (seed Executor) → register (Contribution + bind*)
  → MigrationContribution fragments → host ledger up
  → ModuleRegistration::start
  → install JobHandlerContribution / AdminRuntime from Resource* Contribution
  → bind Shared* → finish() → single Container → HTTP
```

## Contracts / runtimes / adapters

| Layer | Owns | Does not own |
|-------|------|--------------|
| `forge-contracts` | Stable DTOs (Admin spec, Agent run, jobs enqueue, events, obs) | I/O |
| `crates/runtime/*` | Capability behavior (authz, queues, agent runner, Admin CRUD) | Product wiring |
| `crates/adapters/*` | Drivers (Postgres, Axum, Temporal, Rig, OTLP) | Business rules |
| `crates/modules/forge-module-*` | Module contributions (menus, routes, resources, migrations, jobs) | Host process |
| `apps/forge-admin/server` | Profile resolve, wiring slices, host ledger, OpenAPI | Framework internals |
| `apps/api-minimal` / `apps/worker` | Non-Admin Profile proofs | Admin modules |

## Process roles

- **API** — HTTP Admin + system routes; may embed a worker for demos.
- **Worker** — claims jobs (`forge-jobs`); `apps/worker` starts no HTTP.
- **Scheduler** — UTC cron → enqueue; never bypasses unique job keys.
- **api-minimal** — health Contribution smoke; proves base is not Admin-bound.

## Frontend

Single Ant Design Pro SPA at `apps/forge-admin/web`. See [FRONTENDS.md](FRONTENDS.md).

## Norms

[STANDARDS.md](STANDARDS.md) · [ADR-021](ADR/021-module-bundle-profile.md) · [AGENTS.md](../AGENTS.md)
