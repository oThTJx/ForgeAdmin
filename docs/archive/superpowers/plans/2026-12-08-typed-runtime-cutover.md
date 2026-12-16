> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Typed Runtime Cutover Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove the remaining dynamic Forge runtime layer and leave Axum, Tower, typed services, fixed Contributions, explicit generated module registration, and TanStack Query as the only runtime implementations.

**Architecture:** Land the cutover in dependency order: fixed Contribution aggregate, generated explicit registry, typed module services, native Axum/Tower HTTP, then CRUD Query migration. Delete superseded APIs and tests in the same task that replaces them.

**Tech Stack:** Rust 1.88, Axum 0.8, Tower 0.5, Tokio, React 19, TanStack Query 5, TypeScript, Ant Design Pro, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-08-typed-runtime-cutover-design.md`

## Global Constraints

- Preserve Module / Bundle / Profile / Seam / Contribution vocabulary.
- Profile enablement without its Cargo feature fails closed.
- Standard and sample business Modules remain feature-trimmable.
- No compatibility shim for deleted runtime APIs.
- Every behavior change starts with a failing test.
- Do not silently skip a required contribution or service slot.

## Review Focus

- Static Axum routes must beat parameter routes without a Forge matcher.
- 404, 405 + `Allow`, OPTIONS, body limits, auth, idempotency, metrics, SSE and WebSocket behavior must remain.
- CRUD query keys must include every response-changing input and invalidate across all pages of a resource.
- Identity changes must clear all cached data.
- Cargo-feature-trimmed builds must not compile or instantiate disabled Modules.

---

### Task 1: Fixed typed Contribution aggregate

**Files:**
- Create: `crates/compose/forge-assembly/Cargo.toml`
- Create: `crates/compose/forge-assembly/src/lib.rs`
- Create: `crates/compose/forge-assembly/src/contributions.rs`
- Modify: workspace manifests
- Modify: Module crates' `register` implementation
- Delete: `crates/kernel/forge-kernel/src/module/contribution.rs`
- Delete: `crates/kernel/forge-kernel/src/module/registrar.rs`
- Test: `crates/compose/forge-assembly/tests/contributions.rs`

- [x] Add failing tests that merge duplicate providers/jobs fail closed and menu/permission/resource lists merge by fixed fields.
- [x] Run the focused test and confirm RED.
- [x] Define `ModuleContributions` with fixed fields and typed merge methods.
- [x] Change module registration to return `ModuleContributions`; remove the generic registrar and any-typed bag.
- [x] Run kernel, compose, conformance, module and host tests.

### Task 2: Generated explicit module registry

**Files:**
- Create: `scripts/generate-module-registry.mjs`
- Create: `scripts/check-module-registry.mjs`
- Create: `apps/forge-admin/server/src/module_registry.generated.rs`
- Modify: `apps/forge-admin/server/src/module_registry.rs`
- Delete: Kernel `factory.rs`, `forge_module_registration!`, and all link-time registration references.
- Test: `apps/forge-admin/server/tests/module_registry_contract.rs`

- [x] Add a failing test that every compiled `modules.toml` entry has exactly one generated entry and catalog descriptor.
- [x] Generate the concrete registry from `modules.toml` and host Cargo features.
- [x] Replace the handwritten `match` with the generated table.
- [x] Add the drift check to standards CI.
- [x] Run host, CLI inspect, and strip-matrix tests.

### Task 3: Typed startup services

**Files:**
- Modify: host `HostServices`/module factory inputs
- Modify: each Module constructor to store its concrete service state
- Delete: `forge_kernel::di`
- Delete: `ModuleBuildContext`, `ServiceBag`, and `Container`
- Delete: `Inject<T>` and all `Inject<...>` handler parameters
- Test: host binding and feature-trim tests

- [x] Add a failing test proving missing required module services fail before migration/start.
- [x] Define concrete host service fields and per-module state structs.
- [x] Construct modules and routers after all required services exist.
- [x] Remove runtime `Any`/`TypeId` service lookup and scoped request access.
- [x] Run host, module, auth, Admin runtime, worker, and minimal profile tests.

### Task 4: Native Axum/Tower HTTP cutover

**Files:**
- Modify: all Module HTTP handlers and route builders
- Modify: `forge-web-axum` into the only HTTP runtime helper crate
- Delete: `crates/runtime/forge-web`
- Delete: custom extractor/response/handler/middleware/router/request modules
- Delete: tests that only exercise the deleted Forge framework
- Test: adapter contract, auth, idempotency, metrics, openapi, SSE, WebSocket

- [x] Add failing integration tests for native route precedence, unsupported-method `Allow`, body limit, auth, and WebSocket through the final Axum tree.
- [x] Convert handlers to Axum extractors and `IntoResponse`.
- [x] Convert middleware to Tower/Axum middleware.
- [x] Keep route docs/named URLs as metadata checks over the native Axum tree.
- [x] Delete the custom request environment and linear matcher.
- [x] Run all HTTP, host, module, and example suites.

### Task 5: TanStack Query CRUD cutover

**Files:**
- Create: `apps/forge-admin/web/src/admin/query/resource-keys.ts`
- Create: `apps/forge-admin/web/src/pages/crud/use-crud-list.ts`
- Create: `apps/forge-admin/web/src/pages/crud/use-relation-options.ts`
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`
- Delete: `apps/forge-admin/web/src/shell/use-list-surface.ts`
- Delete: `apps/forge-admin/web/tests/shell/use-list-surface.test.tsx`
- Test: CRUD list query and relation-option tests

- [x] Add failing tests for pagination/filter/sort key identity, invalidation across pages, silent refetch, and relation option deduplication.
- [x] Implement explicit Query keys and hooks on TanStack Query.
- [x] Replace CRUD controller list storage with `useQuery`.
- [x] Replace the module-level relation promise map with `useQuery`.
- [x] Remove the old controller and cache tests.
- [x] Run frontend test, lint, typecheck, build, and tab-switch verification.

### Task 6: Whole-system proof

**Files:**
- Modify: ADR-025, STANDARDS, PLATFORM-CONTRACTS, FRONTENDS, AGENTS if needed.

- [x] Run `cargo fmt --all --check`.
- [x] Run the affected Rust suites and `cargo check -p forge-admin-server`.
- [x] Run `pnpm test`, `pnpm lint`, `pnpm typecheck`, and `pnpm build`.
- [x] Run standards, dependency, module registry, frontend, strip-matrix and docs checks.
- [x] Search production source for every deleted symbol and record zero matches.
