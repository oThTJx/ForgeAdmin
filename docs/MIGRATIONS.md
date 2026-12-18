---
audience: developer
status: active
title: Migrations
---

# Migrations

Two phases. **During development (before the first production release) the
schema and every database are disposable**: baselines may be rewritten or
folded, version files may be deleted, the lock is refreshed, and a database is
simply rebuilt — there is no upgrade path or data retention to preserve.
**From the first production release onward** the model is forward-only,
versioned, expand-contract (ADR-033): baselines are immutable and every change
ships as a new version.

## Layout

- `migrations/` directories contain **SQL only**. The host plan/runner live
  next to it in `apps/forge-admin/server/src/database/{schema,runner}.rs`
  (`database::apply / verify / status`).
- v1 baseline: `<owner>/src/migrations/0001_baseline.sql` (host:
  `apps/forge-admin/server/src/database/migrations/0001_baseline.sql`).
  During development, edit it directly and refresh the lock with
  `node scripts/check-migrations.mjs --update-lock`; the lock exists so a
  reproducible schema is pinned between refreshes, not to freeze the schema.
  After the first production release the baseline is immutable: edits require a
  new versioned migration (ADR-033), and the lock moves only for a pure path
  move (keys refreshed, hashes identical).
- Later changes: additional `<owner>/src/migrations/NNNN_snake_name.sql` files,
  registered in
  that owner's `migration_fragments()` as
  `MigrationFragment::new(NNNN, "snake_name", include_str!("migrations/NNNN_snake_name.sql"))`.
- Versions are unique per owner; checksums are name + SQL and are immutable
  once applied.
- Statements that cannot run in a transaction (for example
  `CREATE INDEX CONCURRENTLY`) use `MigrationFragment::non_transactional(...)`
  and must not be combined with other DDL in the same fragment.

## Development phase: rebuildable baselines

While the product is pre-release, any development database may be dropped and
recreated at any time, and an owner's v1 baseline may be rewritten by folding
the `NNNN_*` versions it already carries, deleting the folded files and
refreshing the lock (`node scripts/check-migrations.mjs --update-lock`). No
backup, data migration or N-1 compatibility work is required. The
baseline-shortcut parity gate (`cargo test -p forge-admin-server --test
migrations_gate`) requires a folded baseline to be a complete snapshot of the
chain it replaces: a fresh chain, the v1-only shortcut and the N-1 fixture must
produce identical schema facts, ledger and RLS policies.

This repository folded host versions `0002`–`0003` and module-system versions
`0002`–`0008` into their v1 baselines on 2026-12-17. From the first production
release onward baselines are immutable (ADR-033); the fold above is a
development action, not a frozen production contract.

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

### Release drill

`scripts/release-drill.ps1` runs the whole upgrade story against a disposable
database and writes a JSON record:

```powershell
powershell -File scripts/release-drill.ps1 `
  -DatabaseUrl postgres://postgres:...@127.0.0.1:5432/forge_drill
```

It asserts, in order: the binary refuses to start without
`FORGE_ADMIN_PASSWORD` (no default seed credential), `migrate status`,
`migrate up`, `migrate verify`, and a second `migrate up` that must stay a no-op.
Any unexpected exit code fails the drill; the record goes to
`target/release-drill/release-drill-<timestamp>.json`.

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
  The N-1 half only runs when the binary carries more than one host version
  (`schema::previous_host_version()` is `Some`); a single-version binary prints
  a skip note and, by construction, cannot prove an upgrade. The first release
  that ships a second host version must re-run this gate and treat the N-1
  result as release evidence.
- Checksum drift and module-removal guard.
- `node scripts/check-migrations.mjs` (naming, version uniqueness, destructive
  DDL annotation).
- Self-hosted/Docker variant: `scripts/check-empty-boot.ps1`.

## Development

Development databases are recreated once when adopting this model; afterwards
use `migrate up`. Never edit an applied migration file; add a new version.
