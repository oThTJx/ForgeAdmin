# Upgrading Forge

This guide covers durable format and contract changes. Prefer explicit rejection
over silent dual-read when a major format is unknown.

## Rehearsal (Task 33)

Before promoting a build that touches migrations or durable formats, run:

```powershell
powershell -File scripts/backup-restore.ps1
# or: bash scripts/backup-restore.sh
```

That proves dump → scratch restore → `/ready`, plus
`cargo test -p forge-contracts --test upgrade_formats` (unknown format versions
must still fail closed). See [ops/BACKUP.md](ops/BACKUP.md).

## Readiness, metrics, and worker probe (Task 34)

- `GET /ready` JSON now includes `checks: { db, object_store, job_queue }`.
  Load balancers that only inspected `ready: true` keep working; operators
  should alert on individual `checks.*` flipping false (see
  [ops/DASHBOARDS.md](ops/DASHBOARDS.md)).
- Scrape `forge_domain_failures_total{kind}` for `login` / `delivery` / `job` /
  `webhook` (in addition to existing HTTP/capability series).
- Worker-only processes (`--role worker` / worker profile) write
  `FORGE_WORKER_PROBE_PATH` (default `.dev/worker.probe`) while alive. Point
  host-agent alerts at mtime age ≈ `2 × FORGE_JOB_IDLE_MS` + 30s. Runbooks:
  [ops/RUNBOOKS.md](ops/RUNBOOKS.md).

## Agent run format

- Current: `AGENT_RUN_FORMAT = 2` (`forge_contracts::agent`). Version 1
  documents are rejected, not migrated (development-stage cutover).
- Loading an unknown `format_version` fails with `UnknownFormatVersion`.
- Resume path: serialize with `AgentRunState::to_json`, restore with
  `AgentRunState::from_json`.
- Tests: `cargo test -p forge-contracts --test upgrade_formats`.

## Admin specification

- Current: `ADMIN_SPEC_VERSION = 1` (Stable v1).
- Canonical artifact: `apps/forge-admin/web/src/spec/admin-schema.json`.
- Drift gate: `scripts/ci.sh` regenerates and `cmp`s the committed schema.
- Regenerate:
  `cargo run -p forge-admin-server --bin export-admin-schema --features module-ai -- apps/forge-admin/web/src/spec/admin-schema.json`
  (omit `module-ai` only when intentionally stripping AI Admin resources).

## Module / Profile (ADR-021)

- Extension worldview (`forge-extension-*`, `ExtensionHost`, `apps/*/extensions`)
  is deleted. Move packages into `crates/modules/` and assemble via
  `profile.toml` + `bundles/*.bundle.toml`.
- Hosts must consume Contribution slots from `ModuleApp` / `ModuleRegistration`,
  not free-function seed/route bypass APIs.
- Startup services are typed `HostServices` + Axum `State`/`FromRef`. There is
  no `forge_kernel::di` / `Inject` / TypeId locator (ADR-025).
- Profiles proving non-Admin base: `apps/api-minimal`, `apps/worker`.

## Migrations

- Applied SQL checksums are immutable; `Migrator::check` / host ledger suites
  reject edits (`cargo test -p forge-data --test migration_checksum`). The CLI
  `forge migrate check` path exercises **sample** migrations only and is not
  product release evidence.
- Profile process owns the linear migration ledger; Modules contribute fragments
  through `MigrationContribution` (one mechanism). Host applies host versions +
  contributed fragments after `ModuleAppBuilder::register` and before
  `ModuleRegistration::start`.
- Host version **15** remaps menu `owner_id` from `forge.extension.*` to
  `forge.module.*`. CRM fragments 100/101 keep historical names for checksums.
- Module crates are named `forge-module-*` (ids remain `forge.module.*`).
- Host version **19** is **additive only** for menu presentation columns
  (`MENU_PRESENTATION_SQL`). Frozen `SCHEMA_SQL` is unchanged. Migration 19:
  - adds presentation / runtime columns used by `MenuRecord`;
  - converts historical `button` rows that have path+component into `menu`;
  - deletes remaining `button` rows (and descendants) and cleans role
    `menu_ids` references;
  - fails closed on duplicate enabled paths, broken parents, cycles, or illegal
    types — it does **not** invent fixes;
  - does **not** backfill role `menu_ids` (that is seeder v9).
- Host ledger versions **17** / **18** (`assistant-conversation` /
  `assistant-postgres-fts`) are no longer emitted by new Host builds. Existing
  applied rows stay; schema ownership moves to `forge.module.assistant`
  fragments (local versions **2** / **3**, idempotent `IF NOT EXISTS`).

## Assistant Module boundary (2026-12-09)

- Chat / KB HTTP and menus move from Host (`forge.host.assistant` /
  `forge.host.kb`) to first-class Module `forge.module.assistant`.
- Cargo feature is `module-assistant` (implies `module-ai`). Compiling it alone
  does **not** enable routes.
- Default Admin Profile stays valid without the Module and without
  `[assistant.*]` policy. To enable:
  `--features module-assistant -- --profile apps/forge-admin/profile.assistant.toml`
  (or an explicit Module row + `assistant` Bundle).
- **Hard constraint on first upgraded boot that runs menu sync:** enable
  `forge.module.assistant` (so Module migration local version **1** remaps
  `ops.assistant` / `ops.kb` `owner_id` to `forge.module.assistant`). If the
  Module is absent, seeder prune treats legacy `forge.host.assistant` /
  `forge.host.kb` as inactive owners, deletes those menu rows, and strips role
  `menu_ids` references.
- Rollback: keep the previous Host binary that still owns Host ledger 17/18 and
  Host-mounted routes; do not partially apply Module fragments on that binary.

## Menu management (2026-12-08)

- **Seeder v9** (`forge.module.system.menus`): syncs all active Module/host
  menu seeds via `sync_menu_seeds` (upsert + prune stale owner rows + clean
  role links). Then once, grants all enabled menu ids to non-wildcard roles
  whose `menu_ids` is still empty. Wildcard (`*`) roles stay empty.
- First v9 run refreshes every non-`admin_edited` module-owned row to the new
  full `MenuSeed` fields (icons, flags, …). Rows an admin has saved keep their
  field values; seed lifecycle can still **delete** a row when the owning
  Module drops it from active seeds / active owners.
- Module-owned menus (`owner_id` set) cannot be deleted in the Admin UI; remove
  them by shipping a Module/host seed change and letting sync reconcile.
- **Authorization:** sidebar/tree requires `menu_ids ∩ permission` (fail
  closed). `visible=false` stays in flat routes but not sider/command palette;
  `enabled=false` is omitted from the authorized tree entirely.
- **Client cache:** keys are `forge_menu_tree:v2:<userId>` only. Unversioned /
  v1 keys are deleted on read/write and never parsed as trees.
- **Removed:** `/admin/menus/all`, `backfill_menu_i18n`, semantic `iconKeyFor`,
  `SIDEBAR_HIDDEN_KEYS`, dual CRUD `menusResource` editor path.

## Named routes and URL generation

- Register reverse-friendly routes with `Router::named(name, method, pattern, handler)`.
- Name format: `resource.action` (product host seeds `host.health` / `host.ready` /
  `host.metrics`).
- Build `UrlGenerator::try_from_router` after assembly; duplicate names fail startup.
- `relative` / `absolute` require exact parameter sets (missing and unused are errors);
  path values are percent-encoded. Patterns must not contain `?`.
- Optional `FORGE_PUBLIC_URL` (scheme + authority) enables absolute URLs; invalid values
  fail config load.
- Redirects, notifications, and emails should call `UrlGenerator` instead of concatenating
  path strings.

## Named seeders

- Host migration `13-seed-history` adds `forge_seed_history`.
- Product default: `FORGE_RUN_SEEDS=1` runs pending seeders after migrations /
  module startup. Set `0` to skip entirely.
- `FORGE_SEED_FORCE=1` re-runs when a seeder checksum changes under the same
  version; without force, checksum drift fails closed.
- Stable IDs: `forge.host.admin`, `forge.module.system.menus`,
  `forge.module.orders.sample`, `forge.module.crm.sample`.
- Seeds must be idempotent. The ledger records success only after `Ok`; partial
  writes are author-owned — the advisory lock serializes hosts but does not
  wrap seed body SQL on other connections.

## Messaging email (SMTP)

- Default channel driver logs email/SMS (`LogEmailTransport`).
- Opt-in SMTP: set `FORGE_SMTP_HOST` and `FORGE_SMTP_FROM` (adapter
  `forge-messaging-smtp`). Optional `FORGE_SMTP_PORT` (587/465),
  `FORGE_SMTP_USER` / `FORGE_SMTP_PASSWORD` (both or neither),
  `FORGE_SMTP_TLS=starttls|wrapper`. Plaintext SMTP was removed.
- Admin-configurable integrations vault (`forge-module-integrations`): set
  `FORGE_INTEGRATIONS_PEPPER` (required off loopback). See
  [ops/INTEGRATIONS.md](ops/INTEGRATIONS.md). Verification SMS uses
  `forge-messaging-sms`; Aliyun/Tencent require approved templates. Generic SMS
  campaigns stay disabled until a campaign-template contract is added.
- Integrations migration **v2** historically added
  `forge_payment_webhook_events`; migration **v8** now drops that table and the
  obsolete flat payment rows. Payment authority has moved to
  `forge.module.payment` with no compatibility migration.
  Do not mutate v1 SQL. If an interim build wrote payment DDL into v1 and
  checksum fails, reset that owner ledger row or recreate the DB in non-prod.
- C-end member auth (`forge-module-member`, feature `member`): routes under
  `/member/auth/*` (not a second `/api` prefix on the server). Dry-run gates:
  `FORGE_OAUTH_DRY_RUN` (default **off**; activate
  only with explicit `1`/`true` **and** loopback bind). The obsolete
  `FORGE_PAYMENT_DRY_RUN` switch has been removed; payment has no dry-run
  settlement path.
- No legacy `/admin/notifications*` routes — inbox is `/admin/messaging/inbox` only.

## Object storage and S3

- Local filesystem is the first-boot default under
  `FORGE_STORAGE_LOCAL_ROOT` (default `./data/files`).
- S3/OSS-compatible storage is configured at runtime in Admin → File storage.
  No Cargo rebuild or storage-specific environment variables are required.
- Upload size, formats, quota, image limits, and intent TTL are Admin-managed
  (File storage → Upload policies). Obsolete env vars
  `FORGE_MAX_UPLOAD_BYTES`, `FORGE_UPLOAD_EXTS`, `FORGE_UPLOAD_INTENT_TTL_SECS`,
  and `FORGE_STORAGE_QUOTA_BYTES` are ignored; use deployment envelopes
  `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` /
  `FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS` only for hard ceilings.
- Upload routes: `POST /admin/files/upload-url`,
  `PUT /files/upload?token=...` for local proxy uploads, and
  `POST /admin/files/{intent_id}/complete`.
- Completion streams content inspection + hash verification; oversized,
  mismatched, or policy-violating objects are deleted best-effort.
- Host migration `20-file-storage-backend-identity` records provider and
  fingerprint on files and intents.
- Host migration `21-file-intent-cleanup-state` adds cleanup lease/error state;
  failed object cleanup keeps the intent for retry.
- Uploads stream through the Admin API for both local and S3-compatible
  providers, so browser CORS does not need to expose the storage endpoint.
- Base64 `POST /admin/files` is removed.

## Realtime (SSE / WebSocket)

- `ResponseBody` gained `Stream` and `Upgrade` variants. Idempotency middleware refuses
  to cache streaming / upgrade responses.
- Browser WebSockets use the HttpOnly session cookie; Origin defaults to same-origin.
  Set `FORGE_WS_ALLOWED_ORIGINS` (comma-separated absolute origins) when a separate
  frontend origin must upgrade. Missing / foreign `Origin` fails closed (`403`).
- Production **WSS**: terminate TLS at the edge; Forge still validates Origin. See
  `deploy/README.md` and `docs/ARCHITECTURE.md` for proxy upgrade / SSE buffering notes.

## Application layout

- Profile hosts follow [APPLICATION-LAYOUT.md](APPLICATION-LAYOUT.md):
  `profile.toml` + thin `server`/`main`, optional `http/` / `jobs/` / `events/` /
  `listeners/`, and `database/migrations.rs` + `database/seeders/` when needed.
- Moving host modules must not change migration SQL text or checksums.
- Do not introduce Laravel Rust `models/`, Inertia `resources/`, or SSR directories.
- Business Modules live under `crates/modules/`; assemble via Bundle/Profile.

## Profiles (replace retired templates)

| Profile | Use |
|---------|-----|
| `apps/api-minimal` | Kernel + Web health (no Admin) |
| `apps/forge-admin` | Full Admin Profile |
| `apps/worker` | Jobs worker, no HTTP |

Copy a profile host, adjust path deps, then `cargo check` / `cargo run`.

## Observability and doctor

- Capability attempt spans must carry `traceparent` and `capability.id`.
  Unsupported contract majors fail closed before handler execution; doctor maps
  that class to `CONTRACT_VERSION`.
- Metric names `forge_http_requests_total` and `forge_capability_calls_total`
  are stable-intent; do not dual-register under a second prefix.
- `forge doctor` frozen codes: `CONTRACT_VERSION`, `FEATURE_MISSING`,
  `STARTUP_DI`, `RUNTIME_DOWN`.
