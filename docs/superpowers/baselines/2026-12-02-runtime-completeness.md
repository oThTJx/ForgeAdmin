# Baseline: Forge Runtime Completeness (2026-12-02)

Branch: `feature/forge-runtime-completeness`  
Worktree: `.worktrees/forge-runtime-completeness`  
Recorded after plans 00–08 plus gate remediation.

## Environment

| Capability | Available |
|------------|-----------|
| Postgres (`FORGE_DATABASE_URL`) | Yes — local PostgreSQL 18 (`forge_runtime_gate`) |
| Redis | No |
| Live S3 credentials | No — `forge-storage-s3` live test ignored |
| Node | v26.13.0 (engines warn `>=20 <23`; gates still ran) |
| npm / pnpm store | Yes — `pnpm install` with `allowBuilds.esbuild: true` |

## Backend gate

| Command | Result |
|---------|--------|
| `cargo check -p forge-admin-server` | PASS |
| `cargo test -p forge-contracts -p forge-web -p forge-web-axum -p forge-admin-runtime` | PASS |
| `cargo test -p forge-events -p forge-jobs -p forge-cache -p forge-seed` | PASS |
| `cargo test -p forge-module-storage -p forge-storage` | PASS |
| `cargo test -p forge-storage-s3 --features live` | PASS (1 ignored: live S3) |
| `cargo test -p forge-admin-server` | PASS with Postgres |
| `cargo test -p forge-data-postgres --test pg_migration_checksum -- --ignored` | PASS |
| `powershell -File scripts/check-standards.ps1` | PASS |
| `powershell -File scripts/check-dep-edges.ps1` | PASS |
| `powershell -File scripts/check-canonical-architecture.ps1` | PASS |
| `cargo test --manifest-path templates/admin-app/Cargo.toml` | PASS |

## Frontend gate

| Command | Result |
|---------|--------|
| `node scripts/check-admin-frontends.mjs` | PASS |
| `pnpm lint` | PASS |
| `pnpm typecheck` | PASS |
| `pnpm build` | PASS |

## Realtime / extensions / seeding (live)

- `realtime_auth`: PASS (Origin 403, missing cookie 401, valid upgrade).
- `seed_startup`: PASS (disabled writes nothing; startup twice idempotent).
- `transactional_events` live: PASS (outbox failure rolls back order; relay publishes).
- Orders/CRM: removed duplicate `version` fields after `optimistic_lock` auto-insert.

## Gate remediation included in this tip

- Dollar-quote-aware `split_sql_statements` (migration `DO $$…$$` no longer truncated).
- `apps/forge-admin/web/src/registry.tsx` imports `./pages/…` (was wrongly `../pages/…`).
- Transactional-events principal uses `.with_entry("admin")` + `orders.scope.all`.
- `pnpm-workspace.yaml` `allowBuilds.esbuild: true` (was placeholder text).

## Application layout evidence

Host modules under `apps/forge-admin/server/src/`:

- `app.rs`, `http/`, `jobs/`, `events/`, `listeners/`
- `database/migrations.rs`, `database/seeders/`
- Template: `templates/admin-app` lib `app` with features/notes, http/health, empty registries

Docs: `docs/APPLICATION-LAYOUT.md` linked from ARCHITECTURE / STANDARDS / UPGRADING / README.
