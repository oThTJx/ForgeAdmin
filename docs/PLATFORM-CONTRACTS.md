---
audience: developer
status: active
title: Platform contracts
---

# Platform contracts

Source of truth for public contract levels and allowed dependency edges.
Stability grades for the `0.1.x` line also appear in [`STABILITY.md`](STABILITY.md).
Composition model: [`ADR-021`](ADR/021-module-bundle-profile.md).
Contribution-carried Capability metadata: [`ADR-022`](ADR/022-contribution-contract-metadata.md).

This file is the **dependency-layer authority**. Do not invent parallel
`FOUNDATION.md` or `LAYER-CONTRACTS.md` documents.

## Contract ownership

| Crate | Owns |
|-------|------|
| `forge-contracts` | Versioned DTOs, schemas, query plans, authz outcomes, job/agent wire shapes; **CapabilityDescriptor / CapabilityBinding DTOs** |
| `forge-kernel` | Module lifecycle, Module descriptors / Seams, process roles — no runtime DI container or Contribution registry; no Capability DTO dependency |
| `forge-compose` | Bundle/Profile TOML, patch-by-id, seam preflight; **Capability catalog** built from Module Contribution observations |
| Runtime crates (`forge-web-axum`, `forge-data`, `forge-auth`, …) | Implement contracts; may re-export stable types for convenience |
| `crates/modules/<kind>/forge-module-*` | First-class Modules; return the fixed typed `forge_assembly::ModuleContributions` aggregate (including CapabilityContribution) and declare Seam `provides`/`requires` |
| Profile hosts (`apps/*`) | Resolve Profile/Bundle, assemble Modules, run catalog/preflight before migrations/listeners; projections (HTTP/Admin/MCP) |
| `forge-config` | Multi-source typed config, `SecretString`, schema validation |
| `forge-testkit` | In-memory `TestApp` / `TestClock` / `TestTrace` (+ optional memory providers) |
| `forge-module-ai-api` | Stable `AiGateway`, RouteKey, Operation/request/response DTOs, error codes — **only** cross-module AI dependency ([`ADR-026`](ADR/026-ai-model-gateway.md)) |
| `forge-model` | Control-plane snapshots, route resolution, credential pool, admission/budgets, prompt compile, UnifiedModelGateway engine |
| `forge-module-ai` | Optional Module Contributions (menus, permissions, migrations, Admin HTTP, persistence) |

### Capability metadata ownership (ADR-022)

| Concept | Owner | Notes |
|---------|-------|-------|
| Capability contract metadata | Contribution on a Module | Command/Query/Event; not a top-level ADR-021 noun |
| Atomic descriptor + invoker | `CapabilityBinding` via Contribution | No descriptor-only catalog path |
| Seam | `ModuleDescriptor` | Dependency topo only; never an invokable Capability |
| Projection | Product / runtime surface | References a Capability; Tool ∈ ProjectionKind |
| Layer / dep edges | **This document** + `scripts/check-dep-edges.*` | No second authority file |

## Contract levels

### Authorization contracts (ADR-028)

| Concept | Authority | Notes |
|---------|-----------|-------|
| Permission catalogue | Module `PermissionContribution` | Exact codes only; `*` is the `is_super_admin` account flag, never a node or a role row |
| Grant target | Menu/button node (`MenuContribution`) | Every published code needs at least one `menu`/`link`/`button` node; `dir` carries none |
| Role grant | `forge_roles.menu_ids` | Derived codes; every role carries a server-owned `product_id` and its grants stay inside the product ceiling |
| Data range | Identity attrs `data_scope` / `data_scope_depts` (+ `dept_id` / `dept_scope`) | Role enum `all > dept_and_sub > dept > custom > self`, materialized by `authz_sync`; `PermissionPolicy` reads attrs only |
| Permission pattern | `*` or trailing `p.*` | `permission_pattern_covers`; API-key scopes, issuer coverage, operator grants |
| Tenant scope | Identity attr `tenant` | Users/departments only; menu definitions stay global, while roles are domain-scoped and product-bound |

Every public item is classified as:

- **Stable:** semver compatibility guaranteed.
- **Beta:** usable, may change with migration notes.
- **Experimental:** no compatibility guarantee.
- **Internal:** not for external use.

Stable items use `#[non_exhaustive]` where adding fields is expected. Data
formats use explicit schema versions. Public error codes are stable identifiers,
while human-readable messages may change.

## Module / Profile composition

Hosts resolve `profile.toml` + `bundles/*.bundle.toml` via `forge_compose`, then
instantiate Modules into `ModuleApp`. Modules declare `provides` / `requires`
Seams on `ModuleDescriptor`; preflight rejects duplicates and missing providers
before side effects. A Capability catalog is built from Contribution
observations after registration and before migrations / listener bind (ADR-022).

There is no Extension worldview (`forge-extension-*` deleted) and no
`crates/capabilities/` package tree.

## Schema versions (independent)

- Admin resource specification (`ADMIN_SPEC_VERSION` Stable v1; see `docs/STABILITY.md`)
- Agent run-state format (`AgentTransition` / `AgentEffect` authority; messages format v2)
- Assistant interactive turns (HTTP/SSE over `AgentDriver`; no parallel chat engine)
- Job envelope format
- Query plan wire format
- OpenTelemetry event schema
- Migration manifest
- Profile / Bundle TOML (compose)

## Dependency policy (CI)

`scripts/check-dep-edges.ps1` / `scripts/check-dep-edges.sh` reject at least:

| Package | Must not depend on |
|---------|--------------------|
| `forge-contracts` | Any Forge runtime / adapter / application / module host crate; DB drivers; UI frameworks |
| `forge-kernel` | Adapters, capability runtimes, applications |
| `forge-compose` | Admin modules, host apps, heavy runtimes beyond kernel |
| `forge-module-system` / `task` / `storage` | Sample/ecosystem business modules (`crm` / `mall` / `distribution` / `case-analysis`), deleted `forge-extension-*` |
| Minimal profiles (`api-minimal` / `worker`) | Admin/Agent product wiring (feature-trim + profile selection) |
| Any local package | `forge-extension-api` / `host` / `remote` / `testkit` |

Hard edges ignore optional / dev / build dependencies.

## Runtime implementation authority

- Axum's `Router` is the canonical HTTP route tree. `forge-web-axum` provides
  shared helpers (`WebError`, `RouteCatalog`, middleware, OpenAPI); production
  request matching must not linearly scan route patterns.
- Startup services are typed host values (`HostServices` + Axum `State` /
  `FromRef`). Missing required slots fail closed at Module build time. Do not
  reintroduce a TypeId service locator, `Inject`, scoped/transient lifetimes, or
  a parallel dependency graph unless a concrete runtime requirement proves they
  are needed.
- TanStack Query is the canonical frontend cache for page resources. Explicit
  query keys replace custom resource-cache entries and manual invalidation maps.
- `forge-assembly` owns the fixed typed Module Contribution aggregate. Kernel
  contributions are not a `TypeId`/`Any` bag. HTTP route families are
  `PublicRouterContribution` / `RouterContribution` / `MemberRouterContribution`
  (ADR-029: Bearer-only `MemberPrincipal`, empty-body 401).
- `modules.toml` is the generated source for the feature-gated product module
  registry; a drift check rejects hand-edited output.
## Payment contracts

- `forge-module-integrations-api` owns provider application, merchant
  credential, trust-key, and integration catalog DTOs.
- `forge-module-payment-api` owns normalized payment types, payer auth,
  payable/settlement contracts, provider adapter traits, and provider runtime
  factories.
- `forge-module-payment` owns bindings, methods, attempts, notifications,
  refunds, callback orchestration, runtime snapshots, and jobs.
- `forge-module-payment` contributes `payment.create`, `payment.query`,
  `payment.close`, `payment.refund`, and `payment.reconcile` Capability
  bindings. Admin, Agent, and C-end surfaces call the same typed domain service;
  payment has no dry-run settlement switch.
- `forge-payment-wechat` and `forge-payment-alipay` are protocol adapters.
  Provider SDK or HTTP types do not cross into business modules.
