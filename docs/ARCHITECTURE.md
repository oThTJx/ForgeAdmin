---
audience: developer
status: active
title: Architecture（一页）
---

# Architecture（一页）

Forge = **可裁剪 Kernel** + **Module / Bundle / Profile 组合** + **薄 Profile 宿主**。

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Profiles: apps/{forge-admin,api-minimal,worker} + profile.toml       │
│ Bundles: bundles/*.bundle.toml                                       │
│ Modules: crates/modules/<kind>/forge-module-* (see modules.toml)     │
│ Compose: crates/compose/forge-compose (resolve + seam preflight)     │
├──────────────────────────────────────────────────────────────────────┤
│ forge-web-axum │ forge-auth │ forge-admin-runtime │ forge-jobs       │
│ forge-data     │ forge-agent│ forge-contracts     │ forge-obs/events │
│ forge-run · forge-budget · forge-secret · forge-seed                  │
├──────────────────────────────────────────────────────────────────────┤
│ Kernel: forge-kernel                                                 │
│   lifecycle · Module · Seam topo (no DI / service locator)           │
│   ModuleAppBuilder → ModuleRegistration → finish()                   │
├──────────────────────────────────────────────────────────────────────┤
│ Adapters: axum helpers · postgres · oidc/saml · agent-rig · obs      │
│ Frontend: apps/forge-admin/web (app→layout→ui→runtime→core→spec)     │
│ examples/* = capability slices (not product entry)                   │
└──────────────────────────────────────────────────────────────────────┘
```

## Assembly chain (Admin)

```text
profile.toml + bundles
  → resolve_profile + require_feature + preflight_seams(catalog=Module.descriptor)
  → HostServices (typed slots) → module_builds → ModuleAppBuilder → register
  → MigrationContribution fragments → host ledger up
  → ModuleRegistration::start
  → install JobHandlerContribution + AdminResourceContribution
  → mount Axum State/FromRef → finish() → HTTP
```

## Contracts / runtimes / adapters

| Layer | Owns | Does not own |
|-------|------|--------------|
| `forge-contracts` | Stable DTOs (Admin spec, Agent run, jobs enqueue, events, obs, CapabilityDescriptor / Binding) | I/O; Seam topo |
| `crates/runtime/*` | Runtime behavior (authz, queues, agent runner, Admin CRUD) | Product wiring; Capability catalog authority |
| `crates/adapters/*` | Drivers (Postgres, Axum, OIDC/SAML, Rig, OTLP) | Business rules |
| `crates/modules/<kind>/forge-module-*` | Fixed typed ModuleContributions (menus, routes, resources, migrations, jobs, capabilities, settings, UI slots) | Host process |
| `forge-compose` | Bundle/Profile resolve, seam preflight, Capability catalog from Contributions | Module business logic |
| `apps/forge-admin/server` | Profile resolve, wiring slices, host ledger, OpenAPI / projections | Framework internals |
| `apps/api-minimal` / `apps/worker` | Non-Admin Profile proofs | Admin modules |

**Ontology (ADR-021 + ADR-022):** top-level nouns remain Module / Bundle / Profile /
Seam / Contribution. Capability contract metadata is Contribution-carried and
subordinate; Projection (HTTP / Admin / CLI / Agent Tool) references a Capability.
Tool is a ProjectionKind. No `crates/capabilities/`. Layer authority:
[PLATFORM-CONTRACTS.md](PLATFORM-CONTRACTS.md).

## Process roles

- **API** — HTTP Admin + system routes; may embed a worker for demos.
  Probes: `/health`, `/ready` (`checks.db|object_store|job_queue`), `/metrics`.
- **Worker** — claims jobs (`forge-jobs`); `apps/worker` starts no HTTP; liveness
  via `FORGE_WORKER_PROBE_PATH` (see [ops/RUNBOOKS.md](ops/RUNBOOKS.md)).
- **Scheduler** — UTC cron → enqueue; never bypasses unique job keys.
- **api-minimal** — health Contribution smoke; proves base is not Admin-bound.

## Frontend

Single Ant Design Pro SPA at `apps/forge-admin/web`. See [FRONTENDS.md](FRONTENDS.md).
Page metas are build-time listed in `runtime/bundled-pages.ts` (no full `import.meta.glob`).

## Product SKUs (ADR-034)

A SKU is a Profile with `[compile].features`. Platform control surfaces (product /
tenant / menu admin) compile only under `forge-module-system`'s `platform-console`
feature (host `module-console`); product SKUs omit it. Kernel tenancy/product
mechanics stay in every SKU.

## Norms

[STANDARDS.md](STANDARDS.md) · [ADR-021](ADR/021-module-bundle-profile.md) · [ADR-022](ADR/022-contribution-contract-metadata.md) · [ADR-034](ADR/034-product-editions.md) · [PLATFORM-CONTRACTS.md](PLATFORM-CONTRACTS.md) · [AGENTS.md](../AGENTS.md)
