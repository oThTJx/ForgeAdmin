> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Rust-Native Runtime Refactor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove duplicated runtime infrastructure and make Forge use Axum routing, Rust-owned service instances, and TanStack Query as the canonical implementations.

**Architecture:** Keep Module / Bundle / Profile composition and typed Contribution boundaries. Replace the custom linear route matcher with Axum's native route tree, reduce the DI container to an immutable singleton registry because production uses no scoped/transient services, and move page resource lifecycle from the custom cache hook onto TanStack Query with explicit keys.

**Tech Stack:** Rust, Axum 0.8, Tokio, Tower, React 19, TanStack Query 5, Ant Design Pro

**Spec:** `docs/ADR/021-module-bundle-profile.md` and the architecture review in this conversation.

> **Superseded / completed by
> `docs/superpowers/plans/2026-12-08-typed-runtime-cutover.md`.** Do not execute
> the unfinished tasks below; `forge-web`, `Inject`, and `forge_kernel::di` are
> deleted. Use the typed-runtime cutover plan as the historical record.

## Global Constraints

- Preserve Module / Bundle / Profile / Seam / Contribution vocabulary.
- Do not add a second HTTP framework.
- Keep Profile enablement fail-closed and Cargo feature trimming intact.
- Preserve `Activity` tab caching and direct React Router page transitions.
- Use TDD for behavior changes and run the full affected suites before completion.
- Do not replace Contribution composition in this plan; it remains typed at the composition boundary.

## Review Focus

- Static routes must continue to win over parameter routes.
- OPTIONS, CORS, 405 `Allow`, request IDs, auth middleware, idempotency, metrics, and streaming must behave exactly as before.
- Service registration errors must fail at startup rather than at the first request.
- Query pagination and filters must remain server-driven and cache keys must include every input that changes the response.

---

### Task 1: Native Axum Route Dispatch

**Files:**
- Modify: `crates/runtime/forge-web/src/router.rs`
- Modify: `crates/runtime/forge-web/src/server.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Modify: `crates/adapters/forge-web-axum/src/lib.rs`
- Test: `crates/runtime/forge-web/tests/route_precedence.rs`
- Test: `crates/runtime/forge-web/tests/method_not_allowed.rs`
- Test: `crates/adapters/forge-web-axum/tests/realtime.rs`

**Interfaces:**
- Produces: `Router::handler_layers() -> &[Arc<dyn Middleware>]`
- Produces: `Router::dispatch_matched(&Route, &mut RequestEnv) -> Future<WebResponse>`
- Consumes: `Route { method, pattern, handler, .. }`

- [ ] Add a failing integration test proving the Axum adapter resolves a static route ahead of a parameter route without calling the custom linear matcher.
- [ ] Run the focused route tests and confirm RED.
- [ ] Build an Axum `Router` by grouping `forge_web::Route` entries by pattern and registering native method handlers.
- [ ] Populate `RequestParts.path_params` from Axum `RawPathParams`.
- [ ] Route unsupported methods through the existing middleware stack and preserve JSON 405 `Allow`.
- [ ] Remove the custom path parser and linear dispatch from the production request path.
- [ ] Run focused `forge-web` and `forge-web-axum` suites and confirm GREEN.

### Task 2: Immutable Service Registry

**Files:**
- Modify: `crates/kernel/forge-kernel/src/di/container.rs`
- Modify: `crates/kernel/forge-kernel/src/di/mod.rs`
- Modify: `crates/kernel/forge-kernel/src/di/error.rs`
- Delete: `crates/kernel/forge-kernel/src/di/scope.rs`
- Delete: `crates/kernel/forge-kernel/src/di/lifetime.rs`
- Delete: `crates/kernel/forge-kernel/src/di/graph.rs`
- Modify: `crates/runtime/forge-web/src/lib.rs`
- Modify: `crates/runtime/forge-web/src/server.rs`
- Modify: `crates/runtime/forge-web/src/inject.rs`
- Test: `crates/kernel/forge-kernel/tests/di_prototype_a.rs`
- Test: `crates/runtime/forge-web/tests/router_inject.rs`

**Interfaces:**
- Produces: `ContainerBuilder::{singleton, bind, bind_named}` insert eagerly and return `DiResult<()>`.
- Produces: `Container::resolve<T>(&self) -> DiResult<Arc<T>>` synchronously.
- Produces: `RequestEnv` without a request `Scope`.
- Removes: scoped/transient factories and dependency-graph APIs unused by production.

- [ ] Replace scope-specific tests with a failing test that duplicate registrations still fail at build time and singleton identity is stable.
- [ ] Run the focused kernel test and confirm RED.
- [ ] Store erased instances directly in `ContainerBuilder`; invoke factories during registration.
- [ ] Make `Container::resolve` synchronous and keep the shutdown latch.
- [ ] Remove `Scope` from `RequestEnv` and request construction.
- [ ] Update `Inject<T>` to use the synchronous registry.
- [ ] Run kernel, forge-web, forge-auth, and server tests and confirm GREEN.

### Task 3: TanStack Query Resource Lifecycle

**Files:**
- Modify: `apps/forge-admin/web/src/shell/use-async-resource.ts`
- Modify: `apps/forge-admin/web/tests/shell/use-async-resource.test.tsx`
- Modify: `apps/forge-admin/web/src/pages/audit.tsx`
- Modify: `apps/forge-admin/web/src/pages/dicts.tsx`
- Modify: `apps/forge-admin/web/src/pages/jobs.tsx`
- Modify: `apps/forge-admin/web/src/pages/files.tsx`
- Modify: `apps/forge-admin/web/src/pages/sessions.tsx`
- Modify: `apps/forge-admin/web/src/pages/server-monitor.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/runs/RunsPage.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/integrations/IntegrationsPage.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/campaigns.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/deliveries.tsx`
- Modify: `apps/forge-admin/web/src/admin/modules/messaging/inbox.tsx`

**Interfaces:**
- Produces: `useAsyncResource<T>(queryKey: QueryKey, load, initial, handlers?)`
- Produces: `{ data, loading, initialLoading, error, reload }` backed by `useQuery`.

- [ ] Change the hook test to assert stable query data is reused for an unchanged key and refetched for a changed key.
- [ ] Run the focused hook test and confirm RED.
- [ ] Implement the hook using TanStack Query, keeping only the visible-loading distinction for silent refreshes.
- [ ] Add explicit query keys containing page, page size, submitted filters, and route-specific resource identity.
- [ ] Delete the custom cache read/write path from this hook.
- [ ] Run frontend tests, lint, type-check, build, and tab-switch browser checks.

### Task 4: Whole-System Verification

**Files:**
- Modify: `docs/FRONTENDS.md`
- Modify: `docs/PLATFORM-CONTRACTS.md`

- [ ] Document Axum as the canonical route tree and TanStack Query as the canonical client cache.
- [ ] Run `cargo test -p forge-web -p forge-web-axum -p forge-kernel -p forge-admin-runtime -p forge-admin-server`.
- [ ] Run `cargo check -p forge-admin-server`.
- [ ] Run `pnpm test`, `pnpm lint`, `pnpm typecheck`, and `pnpm build`.
- [ ] Run `scripts/check-admin-frontends.mjs`, `scripts/check-dep-edges.ps1`, and `scripts/ui-tab-switch-layout.mjs`.
