# Baseline: Forge Runtime Completeness (2026-12-02)

Branch: `feature/forge-runtime-completeness`  
Worktree: `.worktrees/forge-runtime-completeness`  
Recorded after plans 00–08 on this branch tip.

## Environment

| Capability | Available |
|------------|-----------|
| Postgres (`FORGE_DATABASE_URL`) | No — soft-skip live DB / seed / outbox / migration PG tests |
| Redis | No |
| Live S3 credentials | No — `forge-storage-s3` live test ignored |
| npm registry (pnpm install) | Unstable — timeouts during lint/typecheck install |

## Backend gate

| Command | Result |
|---------|--------|
| `cargo check -p forge-admin-server` | PASS |
| `cargo test -p forge-contracts -p forge-web -p forge-web-axum -p forge-admin-runtime` | PASS (after relation fixture string fix) |
| `cargo test -p forge-events -p forge-jobs -p forge-cache -p forge-seed` | PASS |
| `cargo test -p forge-admin-storage -p forge-storage` | PASS |
| `cargo test -p forge-storage-s3 --features live` | PASS (1 ignored: live S3) |
| `cargo test -p forge-admin-server` | PASS (DB-dependent soft-skips) |
| `powershell -File scripts/check-standards.ps1` | PASS |
| `powershell -File scripts/check-dep-edges.ps1` | PASS |
| `cargo test --manifest-path templates/admin-app/Cargo.toml` | PASS |

## Frontend gate

| Command | Result |
|---------|--------|
| `node scripts/check-admin-frontends.mjs` | PASS |
| `pnpm lint` | SKIP / FAIL — `pnpm install` timed out reaching registry.npmjs.org |
| `pnpm typecheck` | SKIP / FAIL — same install timeout |
| `pnpm build` | Not run (blocked by install) |

## Realtime / extensions

- `realtime_auth` host tests: PASS (Origin 403, missing cookie 401, valid upgrade).
- `transactional_events` / `seed_startup`: soft-skip without Postgres; non-live cases PASS.
- Orders/CRM AdminResourceSpec: removed duplicate `version` fields after `optimistic_lock` auto-insert (validate_in).

## Application layout evidence

Host modules present under `apps/forge-admin/server/src/`:

- `app.rs`, `http/`, `jobs/`, `events/`, `listeners/`
- `database/migrations.rs`, `database/seeders/`
- Template: `templates/admin-app` lib `app` with features/notes, http/health, empty registries

Docs: `docs/APPLICATION-LAYOUT.md` linked from ARCHITECTURE / STANDARDS / UPGRADING / README.

## Notes

- Intermediate host-test failures (UTF-8 mojibake from PowerShell rewrite; `use forge_admin_server::http` shadowing the `http` crate) were fixed on-branch before the final host PASS.
- Raw command transcript: `docs/superpowers/baselines/_run-log.txt` (local evidence; may be trimmed later).
