# Upgrading Forge

This guide covers durable format and contract changes. Prefer explicit rejection
over silent dual-read when a major format is unknown.

## Jobs unique key is active-scoped (2026-12-11)

`JobQueue` migration 25 (`jobs-claim-fencing`) changes `unique_key`: it now
covers active jobs (`pending` **or** `running`). A producer that relied on
`dedupe_running=false` to enqueue a second job while the first was running must
use a different key, or accept the single-active-job behavior.

Migration 25 fails closed if the existing table already has duplicate active
keys; resolve those rows before upgrading. Migration 26
(`jobs-durable-schedules`) replaces the fire ledger with `next_fire_at` and
drops `forge_job_schedule_fires`; stop scheduler processes before applying it.
Until `ensure_next_fire(now)` runs during the first upgraded startup, Admin
`next_run_unix` may briefly show the migration-time default instead of the
recomputed occurrence.
Migration 28 (`jobs-schedule-rebaseline-marker`) marks only rows that existed
when the durable-schedule migration ran, so later restarts no longer rebaseline
genuinely missed first fires.

## Job run history (migration 27)

Host migration `jobs-run-history` adds `forge_job_runs` plus indexes on
`(job_id)`, `(status, started_at DESC)`, and partial `(finished_at)`. The change
is additive: no downtime beyond a brief `CREATE INDEX` lock. Workers write one
row per successful claim; Admin `GET /admin/jobs/runs` reads it. Retention job
`task.purge_job_runs` (default schedule `task.job_runs.retention.daily`) deletes
finished rows older than seven days and never deletes `running` rows.

## Transactional job enqueue (Plan C)

No new host migration. Requires outbox migration `12-transactional-outbox`
already applied. Payment settle dual-writes `payment.settled` (domain) and
`job.enqueue_requested` (queue) in one transaction; reconcile/refund happy paths
append `job.enqueue_requested` via the payment store. The host listener turns
those events into `JobQueue::enqueue_with` using the required `unique_key`.
Admin redrive and recovery may still enqueue directly.

## Payment hardening fragments 6–7

`forge.module.payment` fragment **6** (`payment-active-attempts`) adds a partial
unique index so one payable keeps a single live attempt. Preflight before
applying:

```sql
SELECT tenant_id, source, payable_id, count(*)
  FROM payment_attempts
 WHERE status IN ('created', 'submitting', 'pending', 'unknown')
 GROUP BY 1, 2, 3
HAVING count(*) > 1;
```

Resolve duplicates (keep the newest, expire/close the rest) until the query is
empty, then migrate.

Fragment **7** (`payment-rate-limits`) creates `payment_rate_limits` only; it is
non-destructive. Attempts created before TTL hardening may still have
`expires_at IS NULL` and are ignored by expiry scan until rewritten. Rollback
leaves the new table and TTL column values in place (safe to ignore).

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

## Identity tenant isolation (2026-12-12)

- `FORGE_TENANT_MODE=required` now partitions **users and departments** (list,
  create, update, delete, password reset) by the session `tenant` attribute;
  cross-tenant ids answer `404`, and role / menu writes require `*`. See
  [ops/MULTI-TENANCY.md](ops/MULTI-TENANCY.md).
- `DELETE /admin/depts/{id}` now answers `404` for an unknown id (previously an
  idempotent `200`). A client that treated department delete as fire-and-forget
  must tolerate (or ignore) the `404`.
- Department saves validate `parent_id`: an unknown parent — or, in required
  mode, one belonging to another tenant — is `400 dept.parent.invalid`.
- Rows written before the flip keep `tenant_id = NULL` and stay invisible in
  required mode; stamp or delete them before enabling it.

## Agent run format

- Current: `AGENT_RUN_FORMAT = 2` (`forge_contracts::agent`). Version 1
  documents are rejected, not migrated (development-stage cutover).
- Loading an unknown `format_version` fails with `UnknownFormatVersion`.
- Additive v2 fields (`system`, `history_len`, `run_deadline_unix`,
  `tool_calls_used`, `store_version`) default when absent; a future major is
  rejected, not silently upgraded.
- Resume path: serialize with `AgentRunState::to_json`, restore with
  `AgentRunState::from_json`.
- Tests: `cargo test -p forge-contracts --test upgrade_formats`.

## Assistant upgrade / restore rehearsal

1. **Backup** — `powershell -File scripts/backup-restore.ps1 -DryRun` (or
   `bash scripts/backup-restore.sh --dry-run`) runs format + tombstone gates.
2. **Apply restore** — only with `-Apply` / `--apply` against a disposable
   source; never overwrite production.
3. **Migrate** — boot the scratch DB so Module migrations (incl.
   `assistant_*`) apply.
4. **Verify counts** — confirm `assistant_run_tombstone` / `assistant_thread`
   exist when `module-assistant` was enabled; tombstone rows survive restore.
5. **Resume tick** — recovery drill:
   `powershell -File scripts/assistant-recovery-drill.ps1 -DryRun`.
6. **Rollback** — drop the scratch DB; keep the dump artifact if investigating.

Tombstoned runs must remain tombstoned after restore: `save_run_state` fails
closed with `tombstoned: restore blocked for run …`. Evidence:
`cargo test -p forge-module-assistant --test agent_store restore_skips_tombstoned_runs`.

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
- Host version **23** (`rbac-v2-menu-buttons`) is **append-only** and carries the
  post-freeze DDL: `forge_module_system::RBAC_V2_SQL` (role `status` / `sort` /
  `data_scope` / `dept_ids` / `builtin` / `created_at` / `updated_at`, dept
  `tenant_id` + index) followed by `forge_module_system::MENU_BUTTONS_SQL`
  (button rows become first-class permission carriers, `dir` keeps no
  permission, `forge_menus_type_check` widened to
  `dir | menu | button | link`). Versions 1 / 19 are frozen; editing their
  constants is a boot-time checksum failure, guarded by
  `cargo test -p forge-module-system --features postgres --test migration_freeze`.
- Host version **24** (`rbac-v2-role-menu-ids-gin`) is **append-only** and adds
  `forge_roles_menu_ids_gin` (`USING GIN (menu_ids)`); it backs
  `roles_for_menu` / `menu_ids @> ...` lookups. Source constant:
  `forge_module_system::RBAC_V2_INDEX_SQL`.
- **Legacy `permissions` column removal** is a one-shot *data* migration, not
  DDL in the ledger: `CatalogStore::migrate_rbac_v2` is invoked by a
  ledger-backed seeder (single run per database), gated on the
  `information_schema` presence of `forge_roles.permissions`, and performs
  `DROP COLUMN permissions` itself. It maps each legacy code to every menu node
  carrying it (`*` → all nodes, `builtin = true`, `data_scope = all`;
  `*.scope.dept` → `dept_and_sub`; otherwise `self`), marks `role-admin`
  builtin, and leaves `dept_ids` empty. Re-running is a no-op
  (`roles_migrated = 0`, `permissions_column_dropped = false`).
- **Overwrite guard (mixed-version window):** the migration only *derives*
  `menu_ids` / `data_scope` / `builtin` for a **genuine legacy row** — one with
  a non-empty legacy list *and* `updated_at = 0`. Only the v2 **authoring**
  paths (`save_role` create/update, the admin seed) stamp `updated_at`, while
  the v1 binary never touched that column, so the stamp is the discriminator.
  The menus bulk grant (`grant_all_enabled_menus_to_empty_non_wildcard_roles`,
  seeder order 10) is a **maintenance** write: it sets `menu_ids` and leaves
  `updated_at` alone, because it runs *before* this migration (order 15) and a
  stamp there would make every pre-migration role look v2-authored (legacy `*`
  never becomes builtin/all, `*.scope.dept` never `dept_and_sub`, button-node
  grants lost with the dropped column). Any non-legacy row (empty legacy list,
  `builtin` seed row, any v2-authored row) is reported in `roles_preserved` and
  left untouched — its `menu_ids` / `data_scope` / `builtin` survive, and the
  only write is a one-time `created_at` backfill. Without this, a v2 edit that
  kept the default `self` scope would be re-derived from a surviving legacy list
  (revoked grants resurrected, legacy `*` re-escalated to builtin/all).
- **Seeder wiring:** `forge.module.system.rbac_v2` (version **1**, order **15**,
  between the menu seeds and the admin seed) is the ledger-backed caller; it
  runs the migration inside a transaction with `SET LOCAL lock_timeout = 30s`
  (`RBAC_MIGRATION_LOCK_TIMEOUT_MS`) so a session stuck on the `forge_roles`
  DDL aborts the seed instead of hanging boot. A lock timeout reports
  `rbac v2 migration timed out waiting for forge_roles lock; retry after current
  admin writes finish` (driver text appended) so the operator knows a retry is
  enough. Seed versions in the same release: menus **11** (`v11-rbac-buttons`),
  host admin **2** (`v2-admin-rbac-v2-marks`), tenant-B sample **2**
  (`v2-tenant-b-root-dept`).
- **User backfill:** after the seed runner finishes, the host calls
  `authz_sync::resync_all_users(catalog, users, invalidation)` once — every
  active account is re-materialized from its roles (permission codes +
  `data_scope` attrs). Only accounts that actually differ are written, so the
  first upgraded boot revokes sessions once and later boots change nothing.
  **Release note:** on a deployment that boots this release for the first time,
  expect **every signed-in operator to be logged out once** (each account whose
  materialized authorization changes has its sessions revoked); later boots are
  no-ops.
  **Legacy direct grants are preserved:** an account with **no role assignment**
  whose `permissions` list is non-empty keeps that list and its scope untouched
  (logged with the user id plus a total count at `warn`). Those grants still
  satisfy API permission checks but are **not menu-visible** until an operator
  assigns a role; the next boot then derives the authorization from the roles.
  Accounts that do hold roles are recomputed exactly as before.
  Seeded marks: `role-admin` is `builtin` / `data_scope = all`; `admin` carries
  `tenant=default`, `data_scope=all`, `dept_id`/`dept_scope=root`; the `root`
  department belongs to `tenant=default`; the tenant-B sample gains its own
  `root-tenant-b` department (`tenant_id = tenant-b`). Blank (`""`) attr values
  are treated as missing and repaired; an operator-chosen department on the
  tenant-B sample is never re-pointed at `root-tenant-b`. The welcome notice in
  the admin inbox is seeded at most once (presence by title, not by unread
  count).
- **Seeded-admin re-grant invariant (documented, unchanged):** the repair
  re-attaches `role-admin` to the `admin` account (and to `tenant_b_admin`) only
  when its role-assignment list is **empty**. A non-empty list — e.g. an
  operator that replaced the seeded role with their own — is never overwritten,
  and no other account is ever granted a builtin role by the seed.
- **Role `dept_ids` semantics:** the column only carries meaning for
  `data_scope = custom`. `remove_dept_from_roles` clears the id for *every*
  scope (order preserved). A `custom` role emptied that way is **deny-all**
  until an operator re-grants departments — the scope is never auto-widened
  (fail-closed). Unknown stored `status` reads back as `disabled` and unknown
  `data_scope` as `self` (both logged), so bad data can never grant access.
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
  `PUT /files/upload?token=...` for `api_proxy` intents, and
  `POST /admin/files/{intent_id}/complete`.
- **Breaking — upload-url response:** includes `delivery` (`direct` \|
  `api_proxy`), `method`, and required `headers`. Clients must PUT bytes to the
  returned target (absolute URL for direct; Admin-relative for proxy).
- **Breaking — complete:** idempotent (repeat returns the same file id);
  `expected_sha256` query is removed (hash comes from the intent). Direct
  intents may complete from `pending` after the browser PUT.
- **Breaking — DELETE `/admin/files/{id}`:** soft-deletes metadata; object
  bytes are purged later by `storage.purge_deleted` (default 7-day retention).
- List/download are tenant-scoped when tenant mode requires attrs; soft-deleted
  rows are hidden. Downloads support Range / ETag / RFC 5987 filenames.
- Completion streams content inspection + hash verification; oversized,
  mismatched, or policy-violating objects are deleted best-effort.
- Host migration `20-file-storage-backend-identity` records provider and
  fingerprint on files and intents.
- Host migration `21-file-intent-cleanup-state` adds cleanup lease/error state;
  failed object cleanup keeps the intent for retry.
- S3 optional fields: `direct_upload` (default false) and `public_endpoint`.
  When direct upload is enabled, configure bucket CORS for the Admin UI origin.
  Local storage remains API-proxy only.
- Scheduled jobs: `storage.reap_upload_intents` (every 5 minutes) and
  `storage.trash.purge.daily`.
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
