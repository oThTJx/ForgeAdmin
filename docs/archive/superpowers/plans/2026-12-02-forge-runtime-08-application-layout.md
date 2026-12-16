> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Application Layout Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Adopt a Laravel-Rust-inspired application layout for templates and the product host without moving platform ownership into applications or emulating an ORM.

**Architecture:** Document the mapping between Forge's platform crates and application modules. Refactor the template first, then extract the product host's process entry, assembly, HTTP handlers, jobs, database, events, and listeners into focused modules.

**Tech Stack:** Rust 1.85, existing forge crates, PowerShell/Bash standards checks, existing admin tests.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- `crates/**` never depends on `apps/**`.
- Only `apps/forge-admin/server` assembles product modules/extensions.
- Business extensions remain under `apps/forge-admin/extensions/`.
- No `models/` ORM directory is introduced.
- Empty ceremonial directories are not created.
- Migration SQL text and checksums do not change when files move.
- No cross-app frontend imports.

## Review Focus

- A file move silently changes migration SQL/checksum ordering.
- The binary entry still owns business/module assembly.
- The template creates directories that imply unsupported ORM or Inertia behavior.
- The host extracts code but duplicates route/middleware registration.
- Standards scripts fail because they expect old paths.

These are asserted in Tasks 1-6.

---

### Task 1: Publish The Application Layout Contract

**Files:**
- Create: `docs/APPLICATION-LAYOUT.md`
- Modify: `docs/ARCHITECTURE.md`
- Modify: `docs/STANDARDS.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/README.md`

**Interfaces:**
- Documents:
  - platform tree as authoritative
  - host `src/{app.rs,routes,http,jobs,events,listeners,database,config}`
  - extension feature modules
  - explicit differences from Laravel Rust (`models`, `resources`, `public`, SSR)

- [x] **Step 1: Write the documentation contract**

Include the trees from spec sections 8.1-8.3 and rules for when a directory should exist.

- [x] **Step 2: Verify required concepts**

Run: `rg -n "src/app.rs|database/seeders|No ORM|business extensions|resources" docs/APPLICATION-LAYOUT.md docs/ARCHITECTURE.md docs/STANDARDS.md`

Expected: every mapping and exclusion is present.

- [x] **Step 3: Commit**

```bash
git add docs/APPLICATION-LAYOUT.md docs/ARCHITECTURE.md docs/STANDARDS.md docs/UPGRADING.md docs/README.md
git commit -m "docs: publish application layout contract"
```

### Task 2: Refactor The Admin Template

**Files:**
- Modify: `templates/admin-app/Cargo.toml`
- Modify: `templates/admin-app/src/main.rs`
- Create: `templates/admin-app/src/lib.rs`
- Create: `templates/admin-app/src/app.rs`
- Create: `templates/admin-app/src/routes/mod.rs`
- Create: `templates/admin-app/src/http/mod.rs`
- Create: `templates/admin-app/src/http/handlers/mod.rs`
- Create: `templates/admin-app/src/http/handlers/health.rs`
- Create: `templates/admin-app/src/features/mod.rs`
- Create: `templates/admin-app/src/features/notes/mod.rs`
- Create: `templates/admin-app/src/features/notes/resource.rs`
- Create: `templates/admin-app/src/config/mod.rs`
- Create: `templates/admin-app/database/migrations/mod.rs`
- Create: `templates/admin-app/database/seeders/mod.rs`
- Create: `templates/admin-app/tests/smoke.rs`

**Interfaces:**
- `[lib]` is named `app`; `main.rs` loads config and calls `app::run`.
- `app.rs` registers the notes resource and exposes the assembled runtime.
- `routes`/`http` declare only the health example.
- `features/notes` owns the sample resource.
- migration/seeder modules exist because this template demonstrates their registration surface.
- No `models` or Inertia directories are created.

- [x] **Step 1: Write a failing template smoke test**

Assert `app::build()` returns an AdminRuntime containing `notes`, health returns
`{"status":"ok"}`, and the migration/seeder registries start empty.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test --manifest-path templates/admin-app/Cargo.toml --test smoke`

Expected: FAIL because the application modules do not exist.

- [x] **Step 3: Implement the template modules**

Move sample resource registration into `features/notes`. Keep the health handler minimal. Add
module declarations only for implemented files.

- [x] **Step 4: Run test to verify pass**

Run:

```powershell
cargo test --manifest-path templates/admin-app/Cargo.toml
powershell -File scripts/check-standards.ps1
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add templates/admin-app
git commit -m "refactor: adopt application layout in admin template"
```

### Task 3: Extract Host HTTP And Jobs Modules

**Files:**
- Move: `apps/forge-admin/server/src/http_handlers.rs` to
  `apps/forge-admin/server/src/http/handlers.rs`
- Create: `apps/forge-admin/server/src/http/mod.rs`
- Create: `apps/forge-admin/server/src/jobs/mod.rs`
- Create: `apps/forge-admin/server/src/jobs/demo.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Test: `apps/forge-admin/server/tests/admin_spec_coverage.rs`

**Interfaces:**
- HTTP handlers are referenced only through `http`.
- `EchoJob` lives in `jobs/demo.rs`.

- [x] **Step 1: Record pre-move behavior**

Run: `cargo test -p forge-admin-server --test admin_spec_coverage`

Expected: PASS before moving files; save the command result for comparison.

- [x] **Step 2: Move HTTP/job code without behavior changes**

Use version-control moves and update only module declarations/imports.

- [x] **Step 3: Run tests to verify behavior is unchanged**

Run:

```powershell
cargo test -p forge-admin-server --test admin_spec_coverage
cargo check -p forge-admin-server
powershell -File scripts/check-standards.ps1
```

Expected: same or stronger pass result.

- [x] **Step 4: Commit**

```bash
git add apps/forge-admin/server/src/http apps/forge-admin/server/src/jobs apps/forge-admin/server/src/http_handlers.rs apps/forge-admin/server/src/lib.rs apps/forge-admin/server/src/app.rs
git commit -m "refactor: extract host http and jobs modules"
```

### Task 4: Extract Database Migrations And Seeders

**Files:**
- Move: `apps/forge-admin/server/src/migrations.rs` to
  `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `apps/forge-admin/server/src/database/mod.rs`
- Modify: `apps/forge-admin/server/src/database/seeders/mod.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Test: `apps/forge-admin/server/tests/admin_spec_coverage.rs`

**Interfaces:**
- Migration definitions are referenced through `database::migrations::run`.
- Seeder modules are referenced through `database::seeders`.

- [x] **Step 1: Record migration checksums**

Run:

```powershell
cargo test -p forge-data --test migration_checksum
cargo test -p forge-data-postgres --test pg_migration_checksum
```

Expected: PASS or explicit Postgres skip; save the result.

- [x] **Step 2: Move database modules without changing contents**

Use version-control moves, update module declarations, and preserve migration vector order and
SQL text exactly.

- [x] **Step 3: Run tests to verify behavior and checksums are unchanged**

Run:

```powershell
cargo test -p forge-admin-server --test admin_spec_coverage
cargo check -p forge-admin-server
cargo test -p forge-data --test migration_checksum
cargo test -p forge-data-postgres --test pg_migration_checksum
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: same or stronger pass result with no checksum change.

- [x] **Step 4: Commit**

```bash
git add apps/forge-admin/server/src/database apps/forge-admin/server/src/migrations.rs apps/forge-admin/server/src/lib.rs apps/forge-admin/server/src/app.rs
git commit -m "refactor: extract host database modules"
```

### Task 5: Extract Events And Listeners

**Files:**
- Create: `apps/forge-admin/server/src/events/mod.rs`
- Create: `apps/forge-admin/server/src/listeners/mod.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/runtime.rs`
- Test: `apps/forge-admin/server/tests/transactional_events.rs`

**Interfaces:**
- Event names and constructors live in `events`.
- Listener registration lives in `listeners`.
- `app`/`runtime` depend on these modules instead of inline listener code.

- [x] **Step 1: Record current event behavior**

Run: `cargo test -p forge-admin-server --test transactional_events`

Expected: PASS when Postgres is configured, otherwise explicit skip.

- [x] **Step 2: Move event/listener declarations**

Move default host listeners and event constants without changing event topics or registration
order.

- [x] **Step 3: Run tests to verify behavior is unchanged**

Run:

```powershell
cargo check -p forge-admin-server
if ($env:FORGE_DATABASE_URL) { cargo test -p forge-admin-server --test transactional_events }
```

Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add apps/forge-admin/server/src/events apps/forge-admin/server/src/listeners apps/forge-admin/server/src/lib.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/runtime.rs
git commit -m "refactor: extract host events and listeners"
```

### Task 6: Update Path-Aware Checks And Record Evidence

**Files:**
- Modify: `scripts/check-standards.ps1`
- Modify: `scripts/check-standards.sh`
- Modify: `scripts/check-canonical-architecture.ps1`
- Modify: `scripts/check-canonical-architecture.sh`
- Create: `docs/superpowers/baselines/2026-12-02-runtime-completeness.md`

**Interfaces:**
- Scripts recognize the new application submodules while continuing to reject forbidden
  `plugins/`, cross-app imports, and dependency inversions.

- [x] **Step 1: Locate hard-coded old paths**

Run:

```powershell
rg -n "src/seeders|src/migrations.rs|src/http_handlers.rs" scripts
```

Expected: every old-path assumption is listed for update.

- [x] **Step 2: Run checks to verify failure**

Run: `powershell -File scripts/check-standards.ps1`

Expected: FAIL only where the checker still expects pre-move module paths; unrelated dirty
worktree failures are recorded separately and not changed by this plan.

- [x] **Step 3: Update checker path expectations**

Update old-path fixtures and expected module paths.

- [x] **Step 4: Run checks to verify pass**

Run:

```powershell
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
```

Expected: PASS.

- [x] **Step 5: Record acceptance evidence**

Load the master plan's final acceptance commands and record actual outputs, skips, and
Postgres/Redis/S3 availability.

- [x] **Step 6: Commit**

```bash
git add scripts/check-standards.ps1 scripts/check-standards.sh scripts/check-canonical-architecture.ps1 scripts/check-canonical-architecture.sh docs/superpowers/baselines/2026-12-02-runtime-completeness.md
git commit -m "chore: verify application layout boundaries"
```
