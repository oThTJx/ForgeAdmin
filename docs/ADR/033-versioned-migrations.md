# ADR-033: Versioned migrations and expand-contract releases

Status: Accepted (2026-12-15)
Date: 2026-12-15
Related: [ADR-006](../archive/research/architecture/ADR-006-data-runtime.md)
(migration contract), [ADR-012](../archive/research/architecture/ADR-012-data-postgres.md),
[ADR-031](031-foundational-multi-tenancy.md) (tenancy)

## Context

Every owner shipped a single `schema-baseline` and development databases were
recreated on change. That cannot upgrade a running SaaS: existing tenants have
data, and rolling deployments require the old and new app versions to share a
database shape. Fresh-database boots were also not exercised in CI, which let
baseline drift (missing tenant columns, RLS SQL bugs) reach a boot failure.

## Decision

Forward-only, versioned, expand-contract migrations per owner.

1. **Units** — each owner (host, module) keeps an ordered version namespace
   under `<owner>/src/migrations/` (`0001_baseline.sql` is the frozen v1);
   subsequent changes append ordered files registered through
   `MigrationFragment::new` (or `non_transactional` for statements that cannot
   run in a transaction). No down migrations.
2. **Execution** — one global Postgres advisory lock spans host plus modules;
   host migrates first, then modules in activation order. SQL and the ledger
   row commit atomically for transactional migrations; non-transactional
   fragments record an attempt row and stop the run on failure.
3. **Modes** — `FORGE_MIGRATION_MODE=boot|verify|off`. `boot` applies and then
   installs RLS; `verify` refuses to start on pending/drift; `off` skips.
   `forge-admin migrate status|up|verify` supports release Jobs and CI; `up`
   also installs RLS so new tenant tables are protected before pods roll.
4. **Expand–contract** — app N runs on schema N and N-1. Same-release DDL is
   additive; destructive changes (drop/rename/type change/NOT NULL on
   populated tables) ship in N+1 after N stopped using the old shape. Large
   backfills run as idempotent batched jobs, not boot migrations.
5. **Freeze** — `scripts/migrations.lock.json` freezes the v1 baselines at
   the first release candidate. Before that cut, refresh it intentionally
   (`node scripts/check-migrations.mjs --update-lock`); after the cut,
   baselines are immutable and checksum drift fails closed.
6. **CI gates** — empty-database boot (migrate up → verify → boot with
   `verify` → `/ready`), baseline↔chain schema parity, N-1 upgrade fixture, and
   a destructive-DDL scan that requires `-- contract:` annotations.

## Alternatives considered

- **Single ordered stream** (Flyway-style one table): the ledger is already a
  single table (`forge_schema_migrations`) with owner-qualified versions; the
  per-owner split is logical namespacing, not 13 tables. Collapsing namespaces
  would lose module autonomy and the removal guard, so it is kept; revisit only
  if modules become independently deployable.
- **Boot-time RLS generation**: rejected; policies now ship as the versioned
  post-migration owner `forge.host.rls`, so the schema is fully described by
  checksummed migrations and boot only verifies.

## Consequences

- Development databases are recreated once when adopting this design; future
  upgrades are incremental and checksum-guarded.
- Rollback is a previous-version redeploy; schema stays at N (N-1 compatible).
- `FORGE_MIGRATION_MODE=verify` is the production pod default; migrations are
  a separate Job.
- Baseline edits after the freeze are forbidden; corrections become v2+.
