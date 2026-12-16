> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Host Test Harness Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Expose one library-backed host entry and assembly surface before adding capabilities that require host integration tests.

**Architecture:** Move host modules behind `lib.rs`, keep `main.rs` responsible only for environment/config/exit handling, and expose `app::run` plus testable runtime/database modules. No module registration or ordering changes.

**Tech Stack:** Rust 1.85, existing forge-admin-server modules and Tokio.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- Only `apps/forge-admin/server` assembles product modules/extensions.
- This plan changes host testability and module ownership, not business behavior.
- Existing dirty-worktree changes are not modified or committed.
- No public product HTTP route is added.

## Review Focus

- `main.rs` and integration tests build different assembly paths.
- A library module cannot see a binary-private host module.
- Moving module declarations changes startup order.
- Tests bind a public port or require live credentials unnecessarily.
- The layout refactor commits unrelated frontend/backend changes.

These are asserted in Tasks 1-3.

---

### Task 1: Expose Host Modules Through The Library

**Files:**
- Modify: `apps/forge-admin/server/src/main.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Create: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/obs.rs`
- Test: `apps/forge-admin/server/tests/host_harness.rs`

**Interfaces:**

```rust
// lib.rs
pub mod app;
pub mod config;
pub mod http_handlers;
pub mod migrations;
pub mod obs;
pub mod openapi_catalog;
pub mod runtime;
pub mod seed;

// app.rs
pub async fn run(config: config::AppConfig) -> Result<(), String>;
```

- [x] **Step 1: Write failing harness import test**

Create an integration test that imports `forge_admin_server::{app, config, runtime}` and asserts
the package exposes the symbols. It must not start HTTP or require Postgres.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test host_harness`

Expected: FAIL because the host modules are binary-private.

- [x] **Step 3: Move module declarations and entry orchestration**

Move the current `main` body into `app::run`. Keep environment/config failure reporting and
process exit in `main`. Preserve module construction and startup order exactly.

- [x] **Step 4: Run test to verify pass**

Run:

```powershell
cargo test -p forge-admin-server --test host_harness
cargo check -p forge-admin-server --bin forge-admin
```

Expected: PASS.

- [x] **Step 5: Commit only harness files**

```bash
git add apps/forge-admin/server/src/main.rs apps/forge-admin/server/src/lib.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/obs.rs apps/forge-admin/server/tests/host_harness.rs
git commit -m "refactor: expose admin host harness"
```

### Task 2: Add Testable Service Construction Without Network Binding

**Files:**
- Modify: `apps/forge-admin/server/src/app.rs`
- Create: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Test: `apps/forge-admin/server/tests/host_bindings.rs`

**Interfaces:**

```rust
pub struct HostBuildInput {
    pub config: crate::config::AppConfig,
    pub database: forge_data_postgres::PgDatabase,
}

pub struct BuiltHost {
    pub container: forge_kernel::di::Container,
    pub router: forge_web::Router,
    pub admin: Arc<forge_admin_runtime::AdminRuntime<forge_admin_runtime::PermissionPolicy>>,
    pub runtime_roles: crate::runtime::RoleRuntime,
}

pub async fn build(input: HostBuildInput) -> Result<BuiltHost, String>;
```

- [x] **Step 1: Write failing binding test**

Use a PostgreSQL connection only when `FORGE_DATABASE_URL` exists. Assert the built container
contains the expected `AdminRuntime`, router metadata is non-empty, and no TCP listener was
bound.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test host_bindings`

Expected: FAIL because assembly is still coupled to `serve`.

- [x] **Step 3: Extract assembly**

Use `HostBuildInput` to connect once in `run`, run migrations, build services/router/container,
then bind/serve. Integration tests call `build` with a dedicated test database.

- [x] **Step 4: Run test to verify pass**

Run:

```powershell
cargo check -p forge-admin-server --bin forge-admin
if ($env:FORGE_DATABASE_URL) { cargo test -p forge-admin-server --test host_bindings }
```

Expected: PASS or an explicit Postgres skip.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/host.rs apps/forge-admin/server/src/lib.rs apps/forge-admin/server/tests/host_bindings.rs
git commit -m "test: expose admin host build harness"
```

### Task 3: Add Isolated Test Configuration

**Files:**
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Create: `apps/forge-admin/server/tests/support/mod.rs`
- Test: `apps/forge-admin/server/tests/config_isolation.rs`

**Interfaces:**

```rust
impl AppConfig {
    pub fn for_test(database_url: impl Into<String>) -> Self;
}
```

- [x] **Step 1: Write failing isolation test**

Assert `AppConfig::for_test` uses loopback/port `0`, disables docs/captcha, enables only
in-memory-safe options, and contains no real password/secret defaults.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test config_isolation`

Expected: FAIL because `for_test` does not exist.

- [x] **Step 3: Implement deterministic test config**

Use an explicit non-secret sentinel password accepted only for tests. Add helpers that avoid
mutating process environment variables from parallel tests.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-admin-server --test config_isolation`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/lib.rs apps/forge-admin/server/tests/support/mod.rs apps/forge-admin/server/tests/config_isolation.rs
git commit -m "test: add isolated host configuration"
```
