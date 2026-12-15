# Versioned migrations + expand-contract releases (design)

Status: Approved for implementation (2026-12-15)
Related: ADR-006 (migration contract), ADR-012, ADR-033 (new),
`docs/MIGRATIONS.md` (new), `docs/UPGRADING.md`

## Problem

Forge currently ships one `schema-baseline` (version 1) per owner and
recreates development databases on change. That is acceptable pre-release but
unusable for a running SaaS:

- Existing tenants cannot be upgraded in place.
- Rolling deployments need the old and new app versions to share a schema.
- A fresh-database boot is not exercised in CI (recent incidents: messaging
  baseline missing `tenant_id`, RLS boolean interpolation, missing OpenAPI
  metadata all passed static gates).

## Decision

Keep the existing per-owner ledger and namespaced migrator; add the
production workflow around it. **Forward-only, versioned, expand-contract.**

### Migration units

- Owner = host (`forge.host`) or one module (`forge.module.*`).
- Each owner owns an ordered sequence under `<owner>/src/migrations/`:
  `0001_baseline.sql` (frozen v1) plus later `NNNN_<name>.sql` files,
  registered with `MigrationFragment::new(version, name, include_str!(...))`.
- Versions are per-owner; host migrates before modules in profile topology
  order.
- A migration has an immutable checksum (name + SQL); editing an applied
  migration fails closed.
- A migration is transactional by default. A fragment may opt out
  (`CREATE INDEX CONCURRENTLY` etc.); non-transactional migrations run outside
  a transaction and are recorded with their attempt outcome.
- **Freeze:** v1 baselines freeze at the first production release. Before that
  (current state) baselines may be squashed. After freeze, all changes append
  v2+ and baselines are never edited.

### Execution model

- One global Postgres advisory lock (`FORGE_MIGRATE_LOCK`) spans the whole run
  (host + all modules), not just the host owner. Instances serialize; the
  leader applies, followers wait and then observe an up-to-date schema.
- Host first, then modules in activation order. Each owner keeps its own
  version namespace and ledger rows.
- SQL and the ledger row commit atomically for transactional migrations.
- Failure stops the run; later fragments do not execute.
- No down migrations. Rollback = redeploy the previous app version (schema N
  stays, because N-1 is required to run on N).

### Release modes and commands

`forge-admin migrate status|up|verify`:

- `status` — owners, applied/pending versions, checksum drift, lock holder.
- `up` — apply pending migrations (used by the pre-deploy Job); exit when done.
- `verify` — no writes; non-zero exit on pending migrations or checksum drift
  (CI and production pods).

`FORGE_MIGRATION_MODE`:

- `boot` (development default): apply at startup, then verify.
- `verify` (production pods): never apply; refuse to start when pending
  migrations or checksum drift exist.
- `off`: skip migration checks entirely (tests/CI tooling that manages its own
  schema).

Recommended rollout: run `migrate up` as an isolated Job against schema N,
then roll pods (verify) while old pods still serve on schema N.

### Expand–contract rules (zero-downtime invariant)

1. App N runs on schema N and N-1. Same-release DDL is additive only: new
   nullable columns, new tables, new indexes, new enum values.
2. Destructive changes (drop column/table/constraint, rename, type change,
   `NOT NULL` without default on populated tables) ship in N+1, after N no
   longer reads/writes the old shape.
3. Four-step column evolution: add new → dual-write/backfill → switch read →
   drop old (drop in a later release).
4. Large backfills run as idempotent batched Jobs, never inside boot
   migrations. Migrations only change shape.
5. `CREATE INDEX CONCURRENTLY` must be a non-transactional fragment and is
   never combined with other DDL in the same fragment.
6. New fragments containing destructive statements must carry a
   `-- contract: <reason>` annotation; a CI scan fails otherwise.

### CI gates

1. **Empty-database boot**: temp Postgres → full migration chain (host + all
   modules) → RLS install → seeds → `/ready` → representative API smoke test.
2. **Baseline parity**: build the schema from the chains only, and from
   baseline files only (fresh install shortcut), then diff
   `pg_dump --schema-only`; any drift fails.
3. **Upgrade test**: schema fixture from the previous release tag (or a
   committed schema dump) → apply new chain → new binary boots and old-shaped
   rows remain readable.
4. **Checksum drift** and **module removal guard** (existing) run in the same
   gate.
5. `check-migrations.mjs`: version ordering/uniqueness, file naming, frozen
   baseline hash (after freeze), destructive-statement annotation.

### Bootstrap and current state

- Development databases are recreated once at the first deployment of this
  design; ledgers then start clean with the frozen v1 baselines.
- The in-flight distribution/messaging/RLS fixes are folded into v1 before the
  freeze (they are pre-release baseline corrections, not v2 fragments).

## Out of scope

- Automatic schema-diff generation (Atlas/push style); migrations are reviewed
  SQL.
- Multi-version server support beyond N/N-1.
- Online logical replication / blue-green database migration.

## Acceptance

- `migrate status|up|verify` work against a real Postgres; boot modes enforce
  pending/drift rules.
- Global lock serializes concurrent migrators; module fragments cannot run
  unlocked.
- Non-transactional fragments are supported and recorded.
- All baselines live in `<owner>/src/migrations/0001_baseline.sql`; v2+
  fragments append in the same directory.
- CI gates (empty boot, baseline parity, upgrade fixture, destructive scan)
  pass and are documented in `docs/MIGRATIONS.md`.
- ADR-033 and UPGRADING updated; development recreation documented.

## Waves

- W1: core engine — transactional flag, status/verify, global lock, CLI +
  env modes, tests.
- W2: move all baselines into `migrations/` directories; add empty-DB boot and
  baseline-parity checks.
- W3: upgrade fixture test, destructive-DDL scan, docs (ADR-033 /
  MIGRATIONS.md / UPGRADING).
