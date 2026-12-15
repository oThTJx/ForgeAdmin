# Versioned migrations W1 Implementation Plan (engine + CLI)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement task-by-task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** Make migrations forward-only, versioned, globally locked, and operable via `migrate status|up|verify` with boot modes, including non-transactional fragments.

**Architecture:** Extend the existing `forge-data` contract (transactional flag, status/verify) and Postgres adapter (non-transactional execution, global advisory lock). Expose a migration-only host assembly entry plus CLI modes; baselines stay v1 in W1.

**Tech Stack:** Rust (sqlx/Postgres, tokio), PowerShell/Node gates.

**Spec:** `docs/superpowers/specs/2026-12-15-versioned-migrations-design.md`

## Global Constraints

- Forward-only: no down migrations; checksum drift fails closed.
- One global advisory lock spans host + modules.
- Transactional by default; non-transactional fragments are explicit.
- Existing ledger tables (`forge_schema_migrations`, `forge_schema_migration_attempts`) unchanged.
- `FORGE_MIGRATION_MODE=boot|verify|off`; production pods use `verify`.
- No behavior change for module DDL in W1 (baselines remain v1).
- Verify with pipefail; targeted clippy with `--no-deps`.

---

## File Structure

| File | Responsibility |
|---|---|
| `crates/runtime/forge-data/src/migration.rs` | `Migration.transactional`, `MigrationStatus`, `Migrator::pending/status/verify`, lockless `up` |
| `crates/adapters/forge-data-postgres/src/migration.rs` | Non-transactional apply, `acquire_global_migrate_lock`, status query helpers |
| `crates/adapters/forge-data-postgres/tests/pg_migration_checksum.rs` | Drift + non-tx + locked-concurrency tests |
| `apps/forge-admin/server/src/database/migrations.rs` | Global lock around `run_with_fragments`; fragment collection API |
| `apps/forge-admin/server/src/host.rs` | Migration-only assembly entry (no HTTP bind) |
| `apps/forge-admin/server/src/main.rs` | `migrate status|up|verify` subcommand |
| `apps/forge-admin/server/src/config.rs` | `FORGE_MIGRATION_MODE` parsing |
| `apps/forge-admin/server/src/app.rs` / boot path | Boot modes: boot/verify/off |

---

### Task 1: Migration contract adds transactional + status

**Files:** `forge-data/src/migration.rs`, tests in same file.

**Interfaces (produced):**

```rust
pub struct Migration { pub version: i64, pub name: String, pub up_sql: String, pub transactional: bool }
impl Migration { pub fn non_transactional(version, name, sql) -> Self }
pub struct MigrationStatus { pub applied: Vec<AppliedMigration>, pub pending: Vec<i64>, pub drift: Vec<i64> }
pub async fn pending(&self, store: &dyn MigrationStore) -> DataResult<Vec<i64>>;
pub async fn status(&self, store: &dyn MigrationStore) -> DataResult<MigrationStatus>;
pub async fn verify(&self, store: &dyn MigrationStore) -> DataResult<()>; // drift or pending => error
```

- [ ] Steps: add failing unit tests (memory store): pending list, drift list without error, verify rejects pending and drift; make `Migrator::up` not acquire/release the lock (locking moves to the caller); transactional flag surfaces to the store via `apply_migration` signature change (`transactional: bool`). Update `MemoryMigrationStore` accordingly. Run `cargo test -p forge-data`.

### Task 2: Postgres adapter executes non-transactional fragments + global lock

**Files:** `forge-data-postgres/src/migration.rs`, `tests/pg_migration_checksum.rs`.

**Interfaces (produced):**

```rust
pub struct MigrateLockGuard { /* holds one pooled connection with the advisory lock */ }
pub async fn acquire_global_migrate_lock(db: &PgDatabase) -> DataResult<MigrateLockGuard>;
```

- [ ] Steps: extend `apply_migration` with `transactional`; tx path unchanged; non-tx path splits statements and executes on the pool, then records the ledger row (attempt row records failure on error). Add guarded `acquire_global_migrate_lock` using `pg_advisory_lock(FORGE_MIGRATE_LOCK)` and unlock on drop. Remove per-owner lock acquisition from `Migrator::up`. Tests: non-tx fragment executes without tx (e.g., `CREATE INDEX CONCURRENTLY` on a scratch DB) and is recorded; two concurrent `run_with_fragments` calls serialize (second waits, applies nothing).

### Task 3: Boot modes + migration-only assembly

**Files:** `config.rs`, `database/migrations.rs`, `host.rs`, `app.rs`.

- [ ] Steps:
  - `MigrationMode { Boot, Verify, Off }` from `FORGE_MIGRATION_MODE` (default `Boot`).
  - `host::build` splits side effects: expose `pub async fn build_for_migrations(input) -> Result<MigrationPlan, String>` returning `{fragments, owners}` without binding HTTP or running seed side effects; reuse the existing module assembly.
  - `run_with_fragments` takes the global lock once (via Task 2 guard), runs host then modules, then releases.
  - Boot path: `Boot` → run then verify; `Verify` → verify only (pending/drift aborts boot); `Off` → skip.
  - Tests: config parsing; verify-mode failure on pending fragment (memory/test harness where feasible).

### Task 4: CLI `migrate status|up|verify`

**Files:** `main.rs`.

- [ ] Steps: extend the hand-rolled flag parser with a `migrate <action>` branch (before HTTP boot). It loads config + profile, connects Postgres, takes the global lock for `up`, prints a stable table for `status` (owner, applied, pending, drift), exit codes: 0 ok, 1 pending/drift, 2 CLI/config error. `up` applies and prints newly applied versions. Add `--help` text. Smoke test manually against the dev Postgres.

### Task 5: Verification

- [ ] `cargo test -p forge-data -p forge-data-postgres` (PG tests with `FORGE_TEST_DATABASE_URL` when available); `cargo check -p forge-admin-server`; `migrate status` against the dev DB (expect all applied, no drift); `migrate verify` exit 0; inject a temporary pending fragment in a test build and confirm `verify` fails (revert).
- [ ] Docs stub in `docs/UPGRADING.md` pointing to W3 migration guide.

---

## W2/W3 outline (next plans, same spec)

- W2: move every module baseline to `migrations/0001_baseline.sql` + ordered registry; empty-DB boot gate; baseline↔chain schema parity (`pg_dump --schema-only` diff).
- W3: upgrade fixture test (previous release schema → new chain → boot), destructive-DDL scanner with `-- contract:` annotation, `docs/MIGRATIONS.md`, ADR-033.

## Self-Review

- Spec coverage: W1 covers transactional flag, global lock, status/verify, CLI+mount modes; W2/W3 cover baseline freeze mechanics and CI gates.
- No placeholders: each task names files, signatures, and verification commands.
- Type consistency: `Migration.transactional`, `MigrationStatus{applied,pending,drift}`, `acquire_global_migrate_lock`, `FORGE_MIGRATION_MODE` used consistently.
