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

- [ ] **Step 1: Write failing harness import test**

Create an integration test that imports `forge_admin_server::{app, config, runtime}` and asserts
the package exposes the symbols. It must not start HTTP or require Postgres.

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test host_harness`

Expected: FAIL because the host modules are binary-private.

- [ ] **Step 3: Move module declarations and entry orchestration**

Move the current `main` body into `app::run`. Keep environment/config failure reporting and
process exit in `main`. Preserve module construction and startup order exactly.

- [ ] **Step 4: Run test to verify pass**

Run:

```powershell
cargo test -p forge-admin-server --test host_harness
cargo check -p forge-admin-server --bin forge-admin
```

Expected: PASS.

- [ ] **Step 5: Commit only harness files**

```bash
git add apps/forge-admin/server/src/main.rs apps/forge-admin/server/src/lib.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/obs.rs apps/forge-admin/server/tests/host_harness.rs
git commit -m "refactor: expose admin host harness"
```

