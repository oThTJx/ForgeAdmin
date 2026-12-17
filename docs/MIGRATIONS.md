---
audience: developer
status: active
title: Migrations
---

# Migrations

Production model: **forward-only, versioned, expand-contract** (ADR-033).

## Layout

- `migrations/` directories contain **SQL only**. The host plan/runner live
  next to it in `apps/forge-admin/server/src/database/{schema,runner}.rs`
  (`database::apply / verify / status`).
- v1 baseline: `<owner>/src/migrations/0001_baseline.sql` (host:
  `apps/forge-admin/server/src/database/migrations/0001_baseline.sql`). It is
  frozen by `scripts/migrations.lock.json`: once the lock exists,
  `node scripts/check-migrations.mjs` fails on any edited baseline.
  Refresh intentionally with `node scripts/check-migrations.mjs --update-lock`
  only before the first production release.
  Pure path moves of a baseline file (no SQL content change) may refresh lock
  **keys** the same way; hashes must stay identical. SQL content edits still
  require a new versioned migration (ADR-033).
- Later changes: additional `<owner>/src/migrations/NNNN_snake_name.sql` files,
  registered in
  that owner's `migration_fragments()` as
  `MigrationFragment::new(NNNN, "snake_name", include_str!("migrations/NNNN_snake_name.sql"))`.
- Versions are unique per owner; checksums are name + SQL and are immutable
  once applied.
- Statements that cannot run in a transaction (for example
  `CREATE INDEX CONCURRENTLY`) use `MigrationFragment::non_transactional(...)`
  and must not be combined with other DDL in the same fragment.

## Pre-release baseline reset

The freeze is `scripts/migrations.lock.json`. **Before the first production
freeze only**, a declared reset may rebuild each owner's v1 baseline
(`0001_baseline.sql`) by folding every `NNNN_*` version that owner already
carried, delete the folded files and refresh the lock with
`node scripts/check-migrations.mjs --update-lock`. The baseline-shortcut parity
gate (`cargo test -p forge-admin-server --test migrations_gate`) requires
folded snapshots: a fresh chain, the v1-only shortcut and the N-1 upgrade must
produce identical schema facts, ledger and RLS policies, so a folded baseline
must be a complete snapshot of the chain it replaces. This repository performed
that reset at the 2026-12-17 freeze: host versions `0002`–`0003` and
module-system versions `0002`–`0008` were folded into their v1 baselines and
the folded files deleted. **After the freeze baselines are immutable**
(ADR-033): every later change is a new `NNNN_*` version, and the lock moves
only for a pure path move (keys refreshed, hashes identical).

## Authoring rules

1. Same-release DDL is additive: new nullable columns, new tables, new
   indexes, new enum values.
2. Destructive changes (drop/rename/type change/`NOT NULL` on populated
   tables) ship one release later. A new fragment containing them needs a
   `-- contract: <reason>` annotation in its first 10 lines.
3. Column evolution is four steps: add new → dual-write/backfill → switch
   reads → drop old in a later release.
4. Backfills are idempotent, batched Jobs — never boot migrations.
5. `node scripts/check-migrations.mjs` enforces naming, per-owner version
   uniqueness and the contract annotation.

## RLS post-migration owner

Tenant row-level-security policies are a **versioned post-migration owner**
`forge.host.rls` (`database/rls/migrations/NNNN_*.sql`; `0001_policies.sql`
installs the generic set, later versions cover tenant tables created after v1
ran), applied after host + Modules in the same locked run. Boot only verifies
classification:

- A new tenant-owned table must ship its `ENABLE/FORCE ROW LEVEL SECURITY` +
  `forge_tenant_*` policies in the migration that creates it, or append a new
  `forge.host.rls` version.
- Boot in `boot`/`verify` mode fails closed when a tenant table lacks policies.
- `migrate status` lists `forge.host.rls` alongside host and module owners.

## Registry consistency

The module fragment registry is **generated from `modules.toml`**
(`database/migration_registry.generated.rs`), exactly like the module registry.
Boot additionally asserts that this generated list equals the fragments
produced by the assembled Modules; a mismatch aborts boot with `migration
registry drift`, so the CLI (`migrate up/verify`) and boot always migrate the
same set.

## Commands and modes

| Command | Use |
|---|---|
| `forge-admin migrate status` | Inspect applied/pending/drift per owner |
| `forge-admin migrate up` | Apply pending migrations (release Job); installs RLS |
| `forge-admin migrate verify` | Read-only gate; non-zero on pending/drift |

`FORGE_MIGRATION_MODE`:

- `boot` — development default; apply then verify, then install RLS.
- `verify` — production pods; never write schema, refuse to start on
  pending/drift.
- `off` — tests/tooling that own the schema.

## Release procedure

1. CI: empty-database boot gate (`scripts/check-empty-boot.ps1`) and migration
   scan.
2. Deploy: run a one-shot Job with `FORGE_MIGRATION_MODE=boot` and
   `forge-admin migrate up` against schema N.
3. Roll pods with `FORGE_MIGRATION_MODE=verify`; old pods keep serving on the
   same schema because N-1 remains compatible.
4. Verify `/ready` and `migrate verify`.

## Rollback

Forward-only: no down migrations. Roll back by redeploying the previous app
version; the schema stays at N because it is compatible with N-1. A failed
non-transactional migration is recovered by fixing forward in a new version
(never by editing an applied file).

## CI gates

- Empty database: migrate up → verify → boot with `verify` → `/ready` →
  status (`scripts/check-empty-boot.ps1`).
- Baseline↔chain schema parity and N-1 upgrade:
  `cargo test -p forge-admin-server --test migrations_gate`
  (fresh chain vs v1-only shortcut vs v1→chain upgrade, schema facts + ledger
  + RLS policies, then `verify`).
- Checksum drift and module-removal guard.
- `node scripts/check-migrations.mjs` (naming, version uniqueness, destructive
  DDL annotation).
- Self-hosted/Docker variant: `scripts/check-empty-boot.ps1`.

## Development

Development databases are recreated once when adopting this model; afterwards
use `migrate up`. Never edit an applied migration file; add a new version.
