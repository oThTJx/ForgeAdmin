# Changelog

格式大致遵循 [Keep a Changelog](https://keepachangelog.com/)。版本遵循 [SemVer](https://semver.org/)（见 [docs/STABILITY.md](docs/STABILITY.md)）。

## [Unreleased]

### Added

- `ModuleKind::Plugin` renamed `Hosted` (serialized `"hosted"`) to make the
  compile-time host requirement explicit; compose / descriptor errors renamed
  (`HostedMissingHosts`, `HostsOnNonHosted`, `HostedSelfHost`,
  `HostedHostMissing`, `HostedChainBroken`). App-catalog wire field
  `plugins` → `hosted`; R8 helper `validate_hosted_menu_mounts`; UI/i18n use
  “宿主模块 / Hosted”. `check-dep-edges` R4/R5 match `hosted`, fail closed on
  an empty hosted target set, capture cargo stderr to a sidecar (no false exit
  101), and default `CARGO_BUILD_JOBS=2` so `--all-features` catalog export
  does not OOM on Windows.
- Drift cleanup: live docs/comments no longer prescribe
  `FORGE_TENANT_MODE=off|required` or invent assistant TenantMode from claim
  presence; host injects `tenant_scoped` into `AssistantRuntimeSlot`; tool /
  audit paths use `TenantScope::from_raw` (Global when attr absent) instead of
  inventing `Single`. Program board marks MT1–MT4 / W2–W4 Implemented;
  superseded design specs carry banners pointing at ADR-030/031;
  `check-docs-claims` fixtures/reasons match `single|multi`.
- The module migration registry is generated from `modules.toml` (uniform
  `migration_fragments()` per module); boot asserts registry/assembly parity.
- RLS policies are a checksummed post-migration owner (`forge.host.rls`) instead
  of boot-time generated SQL; boot verifies classification only.
- Boot fails closed when the configured migration registry and assembled Module
  contributions drift (`migration registry drift`).
- Versioned forward-only migrations per owner with a global advisory lock,
  `forge-admin migrate status|up|verify`, `FORGE_MIGRATION_MODE=boot|verify|off`,
  non-transactional fragments and an empty-database boot gate
  (`scripts/check-empty-boot.ps1`).
- Invite rewards (one-time fixed amount on bind), self-purchase rebates and
  regional agent commissions (district/city/province codes from the mall
  address); level grading metrics (commission, team sales, invites, team size).
- Automatic level up/down at accrual/bind trigger points plus an admin
  re-evaluate action; manual level assignment locks automatic grading.
- Distributor levels (`distribution_level`) with per-level direct/indirect
  rates, self rebate, invite reward, default level and upgrade thresholds;
  manual level assignment with lock/unlock.
- Global commission mode (`percent | fixed`); fixed amounts are per item.
  Tenant, level and catalog rules store both bps and cents pairs.
- Per-level product/SKU catalog overrides (`level_id`, custom mode).
- Commission kinds (`order | self | invite | region`) with snapshots
  (level, mode, quantity, region) and kind-aware idempotency.
- Distribution catalog rules (`distribution_catalog_rule`) keyed by
  `(tenant_id, source_module, subject_kind, subject_id)` with per product / SKU
  participation and bps overrides; unset values inherit `sku → product → tenant`.
- Per-line commission accrual from `commerce.order.settled` lines
  (`source_id = order_id#sku_id`, `product_id` / `sku_id` stored on the
  commission) with whole-order fallback when lines are empty.
- `commerce.order.refunded` carries optional line detail; distribution reverses
  matching line commissions and falls back to every `order_id#` row.
- Admin distribution catalog API (`GET|POST|DELETE /admin/distribution/catalog`)
  and the “分销商品” tab; commission list shows product / SKU and supports
  `source_module` / `source_id_prefix` filters.

### Fixed

- Multi-line refund fallback over-reversal: refunds now allocate across
  distinct source bases.
- Postgres withdrawals debit atomically (`available >= amount`); decide/pay are
  tenant-scoped in the service contract.
- Member overview no longer auto-creates a distributor; only explicit join does.

### Removed

- Sample `forge.module.orders` / `forge-module-orders` (Admin CRUD, menus,
  permissions, payment settlement sink, seed sample). Mall owns commerce orders.
- `forge.module.affiliate` / `forge-module-affiliate` and its Admin surface.
- Framework `ModuleContributions.distribution_hooks` slot; distribution installs
  `DefaultCommissionHook` in its own module lifecycle.
- CPS-era `distribution.plan` AdminResource / Capability
  (`distribution.plan_for`, `distribution.accrue`) and the `distribution_accrual`
  table. Mall commission uses outbox jobs + the member-network ledger only.
- `TenantScope::SingleTenant` and the jobs/outbox `single_tenant` column value.
  `FORGE_TENANT_MODE=single` stamps `Tenant(default)`; envelopes are
  `Tenant | Global` only (ADR-031 §7). Job JSON without `tenant` fails closed.

### Changed

- `FORGE_TENANT_MODE` is now `single|multi` (ADR-031 / MT1). Old `off|required`
  values fail closed at startup. Both modes enforce tenant row scope.
- Assistant `scope_key` uses `tenant:<id>` (e.g. `tenant:default`); the
  legacy `single-tenant` bucket string is gone.
- Admin menus hang under application roots `forge.app.{platform,mall,cms,crm}`;
  the legacy `business` directory is retired (W1c / ADR-030 R8). Plugin menus
  (distribution) mount under the host app root; seed sync rejects orphan
  parents. Frontend menu cache namespace is `forge_menu_tree:v3`.

### Added

- Postgres RLS in the host baseline (ADR-031 / MT3): per-tenant pools set
  `app.tenant_id` / `app.platform`, every tenant-owned table gets force-RLS
  policies, and boot fails closed when a new table is unclassified. Explicit
  resolution boundaries are documented in `docs/ops/MULTI-TENANCY.md`.
- Tenant columns on `forge_outbox`, `forge_jobs` / `forge_jobs_dead`,
  `forge_job_runs`, and `forge_saved_views`; storage object keys are
  tenant-prefixed (`tenant/{tenant_id}/uploads/...`).
- AI route/target scopes use nullable `tenant_id` + `NULLS NOT DISTINCT` unique
  constraints; deployment (`NULL`) and tenant override rows now follow the same
  scope model as settings and application grants.
- Assistant KB documents (`forge_kb_docs`) use nullable `tenant_id` (`NULL` =
  deployment docs); indexing/clearing runs on the platform scope and search is
  tenant-filtered.
- Host baseline: `forge_user_tenants` membership, session `binding_kind` /
  `tenant_id` / `app_key`, `forge_users.is_platform_admin`, login-log tenant
  columns, and `scripts/check-tenant-schema.mjs` (wired into check-standards).
- CRM workbench page at `/biz/crm/workbench` (`biz.crm.workbench`) as the CRM
  application home.
- Payment late-capture compensation: a verified success callback for an expired
  attempt now creates an idempotent full refund through the provider refund job
  instead of only recording a rejection.
- Schedule creator identity: cron schedules persist the saving principal and
  fired jobs run under that actor, so revoked/deleted creators fail closed.
- C-end tenant gate: member auth resolves against the live tenant registry and
  rejects unknown or disabled tenants on every login/registration path.
- Distribution hooks now apply to the two-tier member network; tier two keeps
  the configured ratio to tier one.
- AI persistence detects current-thread runtimes and uses a dedicated blocking
  runtime instead of `block_in_place` panics; order status + history writes are
  a single atomic statement.
- Member distribution network: 3-level tree, two-tier commission, frozen release,
  proportional refund reversal, member withdrawals and Admin console.
- Marketing flash sales: SKU price, quota, per-member limit, atomic reservation
  and timeout/cancel restoration.
- Marketing campaigns: group buy (member target, per-member starts, expiry,
  success-then-order at group price), bargain (deterministic per-helper
  reduction to a floor price, help limits, success-then-order) and points mall
  (points + stock deduction, per-member limit, zero-price paid order with
  compensation), each with Admin CRUD, record consoles and member APIs.
- Commerce phase 2: brands and freight templates, member levels/points/growth
  with daily sign-in and level discounts, full-reduction rules, order timeout
  expiry, persistent cart and cart checkout, coupons with claim quota
  and pro-rata discount allocation, RMA returns with inspection-to-refund,
  logistics events, verified reviews with moderation, invoice requests, sales
  reports, expanded product search, merchant currency and product tax, in-app
  order notifications, and payment-module payable/settlement/refund bridges.
- Content module (`forge.module.cms`): pages, banners and announcements with
  tenant scoping, publish windows, Admin CRUD and public/member reads.
- Standard commerce module (`forge.module.mall`): single (`FORGE_MALL_MODE=single`,
  default) and multi-merchant modes, merchants/categories/SPU+SKU catalog,
  inventory ledger and reservation, checkout split per merchant, order
  lifecycle (pay/ship/deliver/cancel), item-scoped refunds with proportional
  commission reversal, tenant-scoped merchant ledger and settlement windows,
  Admin + member HTTP surfaces, and a four-tab Admin page
  (`docs/COMMERCE.md`).
- Budget governance v2: standalone `forge-budget` runtime with hierarchical
  platform/tenant/route policies, UTC day/month windows, hard/soft stop,
  expiring reservations settled to actual cost, deduplicated threshold alerts,
  and Admin `/budget-status` + `/budget-alerts` APIs. Schema v8 replaces the
  legacy tenant-keyed lifetime ledger.

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.
- Hardened the runtime boundary: resolved Profile once per boot, typed the
  session-cookie Secure flag, trusted forwarded client IP only when configured,
  made route collisions fail closed, and excluded SSE/WebSocket/file streaming
  from the generic request timeout.
- Replaced unmaintained `chrono` with `time` in payment code and adapters.
- Modernized dependency lines: OpenTelemetry/tonic 0.33/0.14, reqwest 0.13,
  TOML 1.x, tower-http 0.7, image 0.25, tokio-tungstenite 0.29, and shared
  workspace base64; removed duplicate axum 0.7 / tower 0.4 / reqwest 0.12 lines.
- Raised the MSRV to Rust 1.98 to match current adapter floors; CI now runs a
  full all-target/all-feature check on 1.98.
- Raised frontend quality gates to strict unused checks, zero lint warnings, and
  canonical list-query emission; removed the duplicate auth provider and legacy
  menu-cache cleanup path.

### Removed

- Removed unused host cache configuration, unused direct Cargo dependencies,
  assistant store compatibility shims, empty OTEL compatibility test, and the
  request-time customer-secret environment lookup.

### Fixed

- Fixed metrics authentication to use `Authorization: Bearer` only, fixed
  nginx SSE/file timeouts and upload buffering, fixed MIT-0 license admission,
  and refreshed stale advisories/ignored dependency entries.
- Hardened CORS origin parsing (HTTP(S)-only, no wildcard/userinfo/path/query),
  preflight rejection, `Vary: Origin`, strict forwarded-IP validation, and
  fail-closed config parsing for malformed session TTL / test-send allowlists.

### Added

- Payment hardening: 30-minute attempt TTL with provider timeouts, close-then-
  expire recovery, order-not-found grace, WeChat refund notify verify/route,
  tenant-scoped operator refunds + Admin attempt/refund detail, shared create/
  refund/webhook rate limits (fail closed), `/admin/payment-health` and CSV
  report, and bounded payment domain metrics/runbooks.
- SMS/email outbound campaign pipeline: asynchronous fan-out, idempotent
  notify keys, templated email (locale + multipart SMTP compliance headers),
  template-driven campaign SMS (`sms_mapping` / opt-out), signed public
  unsubscribe (`FORGE_MESSAGING_UNSUBSCRIBE_KEY` + `FORGE_PUBLIC_URL`),
  consent/quiet-hour policy, delivery statuses including `uncertain`, Admin
  template workbench with capability-truthful channel pickers, and
  integrations ledger fragment 10 dropping unused `forge_sms_templates`.
- Jobs execution safety: claim-token fencing (`lease_token` / `lease_lost`),
  delivery counting with a pre-handler dead-letter cap, active-scoped
  `unique_key`, durable schedule `next_fire_at` with catch-up/skip policy,
  migration 25/26, and schedule fired/misfire/error domain events.
- Unified email/SMS verification delivery with secure chained challenges,
  channel-scoped test mode and allowlists, audited encrypted test inbox,
  test-only members, real Aliyun ACS3 and Tencent TC3 adapters, hardened SMTP,
  and durable PostgreSQL rate limits. Legacy SMS-only routes, storage, host
  drivers, and `FORGE_SMS_DRY_RUN` were removed without compatibility paths.
- Unified email, SMS, storage, and channel configuration workbench:
  provider field metadata and server-side validation, explicit saved/verified
  state, per-capability default activation, write-only secret clearing, and
  focused integration frontend/backend tests.
- Production-shaped payment architecture (`forge.module.payment`):
  application/merchant/trust-key ownership in integrations, immutable runtime
  snapshots, server-authoritative payables, binding-specific callbacks,
  transactional settlement Outbox, WeChat Native/JSAPI/Mini Program/APP/H5,
  Alipay Page/WAP/APP/Mini Program, refunds, reconciliation, and dedicated
  configuration/operations Admin surfaces. Old flat payment cards, fixed
  callbacks, `/member/payments/intent`, and the old webhook event store were
  removed with no compatibility path.
- Payment operations now include atomic refund reservation, provider-query
  reconciliation with transactional settlement, notification redrive,
  audit on every payment write, per-peer H5 IP handling, exact return-URL
  allowlists, bounded domain metrics, immutable provider identities, and a
  scheduled recovery path for interrupted `submitting` payments/refunds.
- Unified AI model gateway (`forge.module.ai` / `module-ai`): RouteKey-based
  `AiGateway`, control-plane Admin UI, credential pools, budgets, prompts,
  invocation/usage surfaces, conformance fixtures, and ops runbook
  [`docs/ops/AI-MODEL-GATEWAY.md`](docs/ops/AI-MODEL-GATEWAY.md)
  ([`ADR-026`](docs/ADR/026-ai-model-gateway.md)).
- Durable assistant turn runtime (Experimental): `AgentDriver` + host
  `PgAssistantAgentStore`, Capability/docs tool projection into the turn
  `ToolRegistry`, Admin audit adapter, operator/customer turn HTTP, SSE event
  stream (`Accept: text/event-stream`) with JSON poll fallback, streaming
  gateway governance parity with `invoke`, host recovery poll +
  `LISTEN assistant_run_wake` → `resume_run` (approval/cancel wake only; event
  append does not notify), HTTP `accept_turn` then async `resume_run`, and a
  provider-free **fixture** matrix
  (`scripts/ai-eval/fixtures/assistant-runtime.json`; smoke via `--execute`).
  Full executable matrix remains open. Durable `/admin/runs` stays on RunKind
  executors (not `invoke_capability_tool`).

### Fixed

- Payment refunds: an ABNORMAL WeChat refund keeps its amount reservation until
  SUCCESS/CLOSED, so a late SUCCESS cannot over-refund; succeeded totals are
  guarded at the store boundary. Late paid callbacks now record
  `payment_callback/rejected` with `PAYMENT_LATE_CALLBACK`; refund mismatches
  emit `payment_refund/rejected`; signature failures emit
  `payment_callback/verify_failed`; operator refunds audit
  `idempotency_key`/`reason` and skip the audit row on idempotent replay.

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- Admin messaging deliveries default to masked `address` / `error` on
  `GET /admin/messaging/deliveries` and CSV export (`address_redacted` /
  `error_redacted` headers). Escape with `include_address=1` plus
  `messaging.delivery.pii`. Campaign detail now returns read-time
  `progress` + derived `truth` (`accepted` / `partial` / `in_flight` /
  `failed`); no persisted outcome field.
- Member self-service routes `/member/auth/{me,profile,verification/bind,logout}`
  now require ADR-029 `MemberPrincipal` (Bearer-only middleware). Disabled
  members can no longer call `logout` to revoke their own token (middleware
  returns empty-body 401 before the handler).
- Upload policies are Admin-managed (global boundary + named purpose policies,
  format catalog, content inspection). Deployment envelopes are
  `FORGE_STORAGE_ABSOLUTE_MAX_UPLOAD_BYTES` and
  `FORGE_STORAGE_ABSOLUTE_MAX_IMAGE_PIXELS`. Obsolete
  `FORGE_MAX_UPLOAD_BYTES` / `FORGE_UPLOAD_EXTS` / `FORGE_UPLOAD_INTENT_TTL_SECS`
  / `FORGE_STORAGE_QUOTA_BYTES` are no longer read.
- File storage now defaults to an OpenDAL-backed local filesystem provider,
  supports runtime-selected S3/OSS-compatible providers with path/virtual-host
  addressing, streams uploads/downloads and SHA-256 verification, records
  provider/fingerprint identity per file, and removes the Base64 upload route
  and `storage-s3` build feature.
- AI Profile TOML is slim (`enabled` / `bootstrap_seed`); connections, models,
  and routes are control-plane records. Removed Purpose / single-row policy JSON
  path with no compatibility shim.
- Operator/customer assistant cut over from one-tool `POST …/chat` to durable
  turn/run/approval routes; legacy `assistant_conversation` / `AgentRunner` /
  `forge-agent-rig` paths are removed (development-stage clean cutover).
- Menu management cutover: strict `MenuRecord` / `MenuWrite` / `MenuTreeNode`,
  additive migration 19 + `MenusSeeder` v9 (`sync_menu_seeds` + one-shot empty
  `menu_ids` backfill), Iconify seeds/icons, `forge_menu_tree:v2` cache, and a
  dedicated Menus admin page (removed dual CRUD `menusResource` / `/admin/menus/all`
  / `iconKeyFor` / `backfill_menu_i18n`).
- Messaging now has one publisher graph: the host builds `MessagingService`
  once and the Module consumes it through `MessagingPublisherSlot`, so jobs and
  HTTP routes can no longer drift. The unreachable member-campaign surface
  (trait methods, request type, host resolver) is removed; member inbox,
  preferences, and `notify_recipient` remain.
- C-end payment routes moved from `PublicRouter` to ADR-029
  `MemberRouterContribution`: they consume `MemberPrincipal`, reject
  test-only members, and no longer re-parse bearer tokens or resolve a session
  a second time. `PaymentPayerAuth` is now only the provider-subject link used
  by JSAPI / Mini Program scenes.
- Payment Admin tenant resolution now fails closed under
  `FORGE_TENANT_MODE=required` when the user has no `tenant` attribute instead
  of silently querying the `default` tenant.
- Admin permission guards share `forge_auth::{has_permission,
  require_permission}` instead of seven hand-copied wildcard checks; payment
  store drops its unused attempt/notification/refund/outbox methods.
- The notification bell is query-backed: inbox rows and unread count come from
  TanStack Query, realtime frames invalidate instead of merging a second local
  copy, and the gap-specific `after_seq` fetch is gone.
- `EnqueueOptions::dedupe_running` (no-op source-compatibility field) and the
  legacy `plugins.{id}` config fallback are removed; `extensions.{id}` is the
  only configuration path validated by `ConfigSnapshot::validate_extension`.

### Fixed

- Job enqueue now preserves envelope-carried `unique_key` / `priority` and
  dedupes through both `enqueue` and `enqueue_with` on Memory/File/Postgres;
  Postgres dedupe is serialized with a transaction advisory lock instead of
  matching unique-index error text, so payment settlement/reconciliation
  idempotency holds under concurrency. Payment/outbox producers now call
  `enqueue_with` explicitly.
- A panicking handler is contained and processed through the normal
  retry/dead-letter policy instead of unwinding the worker task (which
  previously stopped the whole worker role). Job success/failure/retry
  decisions and outcomes are logged and counted as bounded domain events.
- Workers can run multiple claim loops in one process via
  `FORGE_JOB_CONCURRENCY` (default `1`), and `JobDefinition::timeout` bounds a
  handler so a stuck job fails through the normal retry/dead-letter path.
- Scheduler list/claim/enqueue failures are now visible in the Admin failure
  list, an enqueue failure releases its fire claim for same-minute retry, the
  multi-replica fire ledger is pruned, and creating/updating a schedule
  requires the author to hold the target job's permission.
- `FORGE_TENANT_MODE=required` preflight now uses an explicit
  `FORGE_TENANT_UNSCOPED_ALLOW` (plus builtin core prefixes) instead of a
  hard-coded silent prefix skip; AI provider `base_url` is validated on write
  and probes use a no-redirect client.
- OpenAPI catalog covers storage `GET /admin/files/capabilities`,
  `POST /admin/files/reaper`, and task schedule preview/pause/resume/run-now /
  dead-letter purge routes so `build_checked` matches the assembled Router.
- `scripts/check-registry-matrix` expected module lists now match `modules.toml`
  (distribution / mall / affiliate / case-analysis under the matching features
  and `--all-features`), so the CI registry gate no longer fails closed on a
  stale allowlist.
- Analytics capabilities are included directly in capability preflight instead
  of mutating the already-frozen Contribution registry during host assembly.
- Removed descriptor-only `capability.case.*` declarations from the
  case-analysis module until real `CapabilityBinding`s exist.
- Durable run executors are wired only for kinds contributed by **enabled**
  Modules (`RunKindContribution`); compiling `module-case-analysis` without
  enabling the Module no longer exposes `case.analysis`.
- HTTP MCP `from_admin` no longer takes a fake empty-perm principal; the
  stored actor is an explicit deny-all `mcp-unbound` placeholder and request
  paths must pass the session principal.

### Added

- Ops runbooks (`docs/ops/RUNBOOKS.md`) and dashboard/alert notes
  (`docs/ops/DASHBOARDS.md`); `/ready` now reports `checks.db` /
  `object_store` / `job_queue`, and workers refresh
  `FORGE_WORKER_PROBE_PATH`.
- Prometheus `forge_domain_failures_total{kind}` for login / delivery / job /
  webhook failures.
- Admin frontend coverage gate: affiliate resource map, optional-module menu
  seeds, orphan registry keys and orphan `src/pages` detection.
- `forge_run::RunKindContribution` so Modules can advertise durable run kinds.
- Module-level tests for `forge-module-orders` (resource shape, soft-delete
  filter typing, Contribution registration).

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- Documentation now has a complete live-doc entry path: quick start, configuration
  reference, user guide, AI platform operations, AI collaboration protocol,
  testing, troubleshooting, contribution, security, and PR guidance. The
  live-doc link gate now covers 41 operational/authority documents and still
  rejects dead links and missing commands.
- Docs / AGENTS / STANDARDS / ARCHITECTURE / bundles README clarify the module
  inventory (`modules.toml`), mark mall/distribution/affiliate as optional
  ecosystem proofs, and spell out that profile `[ai]`/`[assistant]`/`[agent.runs]`
  need matching Cargo features (`assistant`, `agent-run`, …) on the default
  product binary.
- Customer assistant routes now require a signed `Authorization: Bearer` session
  token verified with `FORGE_CUSTOMER_SESSION_SECRET`; the previous unsigned
  `x-forge-customer-id` header path is removed. Operator and customer assistant
  conversation IDs are scoped by the authenticated principal.
- Assistant host wiring now uses the purpose-routed `ModelGateway` and fails at
  startup when the configured provider key is missing.
- Assistant conversations persist in Postgres (`assistant_conversation`) with
  authenticated-user-scoped session IDs.
- Assistant composes `CapabilityToolSource` from the single catalog and passes
  the authenticated principal's permissions into each invocation.
- Knowledge search uses Postgres FTS (`forge_kb_docs`) with audience filtering,
  content-version checks, and citations; MemoryKb remains a test fixture.
- Minimal worker profiles consume jobs through `PgJobQueue` rather than a
  process-local memory queue and initialize the queue schema on boot.
- HTTP MCP is projected from the live `AdminRuntime` and its audit sink. The
  stdio binary proxies to the same host `/mcp` endpoint with a bearer session;
  `--fixture` remains an explicit local-only mode.
- Unconfigured durable run kinds return `503` instead of creating orphaned run
  records.
- Durable runs execute through the host, use Postgres-backed dedupe, persist
  artifact references, write bytes to the configured object store, and
  reconstruct pending review checkpoints after restart.

## [0.1.0] — 2026-12-04

Plan 0 Final Checkpoint: release readiness and contract fidelity.

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- Product narrative and live-doc gates now match shipped reality: README leads
  with typed contracts / compile-time trim / fail-closed / single binary;
  ROADMAP drops blanket “完成”; `scripts/check-docs-links.mjs` guards the
  live-doc allowlist; standards paths use `git ls-files` (tracked) honesty.
- Public Extension/plugin terminology is removed from current product surfaces.
  The tracked remote-extension protobuf is deleted, UI copy refers to Modules,
  and standards gates reject the superseded vocabulary.
- Generated Admin schema hashing is line-ending invariant; Windows CRLF
  checkouts now validate against the same content hash as LF CI checkouts.
- Dashboard analytics are aggregate-backed: exact 7-day login trend, role
  distribution, and recent rows no longer depend on 200-row client samples.
- CRUD list pages expose typed field filters and saved views persist columns and
  filters together.
- `api-minimal` and `worker` use first-class `forge-module-health` and
  `forge-module-worker` crates instead of app-local Module implementations.
- Login uses accessible action/link colors, stronger muted text, explicit
  focus-visible styling, and the purple/glow decorative treatment is removed.
- Product and design truth now live in `apps/forge-admin/web/PRODUCT.md` and
  `DESIGN.md`.

- **ADR-021 Module / Bundle / Profile cutover**: all first-class packages live under
  `crates/modules/`; composition via `forge-compose` + `bundles/*.bundle.toml` +
  thin `apps/*/profile.toml` hosts. Deleted `forge-extension-*`, `ExtensionHost`,
  `apps/*/extensions`, `crates/capabilities`, and duplicate `templates/{minimal-api,worker-service,admin-app}`
  (replaced by `apps/api-minimal` and `apps/worker`). Host assembly consumes
  Contribution slots only; standards/CI gates forbid Extension revival.

### Added

- Named seeder runtime (`forge-seed`): ordered checksummed seeders, memory +
  Postgres ledger (advisory lock), host flags `FORGE_RUN_SEEDS` /
  `FORGE_SEED_FORCE`, migration `13-seed-history`, and product seeds
  (`forge.host.admin`, menus, orders/crm samples). Umbrella feature `seed`.
- Object storage path: Admin files use `Arc<dyn ObjectStore>` for bytes with
  Postgres metadata; `FORGE_STORAGE_DRIVER=local|s3`, host feature `storage-s3`
  (live AWS SDK presign), upload intents (`POST /admin/files/upload-url` +
  `POST /admin/files/{intent_id}/complete`), and migration `14-file-upload-intents`.
  Credentials come only from the AWS credential chain; unsigned URLs are never
  labeled presigned. Completion verifies object size via `head` before hashing.
- Realtime transport: SSE (`ResponseBody::Stream` / `WebResponse::sse`) and WebSocket
  upgrades (`ResponseBody::Upgrade`) via `forge-web` + `forge-web-axum` (compression
  excluded for event-stream/upgrades; graceful shutdown closes active sockets). Host
  demo route `GET /realtime/ws` requires session/Bearer auth and `OriginPolicy`
  (default same-origin; optional `FORGE_WS_ALLOWED_ORIGINS`). WSS TLS terminates at a
  reverse proxy — see `deploy/README.md` / `docs/ARCHITECTURE.md` (`Upgrade`,
  `X-Accel-Buffering`).
- Named routes + `UrlGenerator`: `Router::named`, duplicate-name startup failure, percent-encoded `relative`/`absolute` reverse URLs, optional validated `FORGE_PUBLIC_URL`, and DI `Arc<UrlGenerator>` on the product host (`host.health` / `host.ready` / `host.metrics`).
- Admin field validation enforcement: declared `FieldValidation` on `FieldSpec` is compiled at registration and applied on create / PATCH / PUT / XLSX import before persistence; failures return HTTP `400` with envelope code `validation_failed` and additive `details.validation[]` (`field` / `code` / `message`). OpenAPI record schemas emit matching `minLength` / `maxLength` / `pattern` / `minimum` / `maximum` / `enum` / `default` / `required`.
- Host test harness: library-visible `forge-admin-server::{app,host,config}` with `app::run`, `host::build`, and `AppConfig::for_test` for integration tests without binding a public port.
- Agent/background foundation (Plan 05): wrap-Rig-with-ledger adapter (`forge-agent-rig`), Langfuse via OTLP (`forge-obs-langfuse`), and reusable conformance suites (`forge-conformance` jobs/agent/observability) wired into `scripts/ci.sh`.
- **Admin resource specification Stable v1** (`AdminResourceSpec` / `ADMIN_SPEC_VERSION`): fields, views, filters, relations, actions; authorized metadata (`GET /admin/meta*`); saved views; deterministic schema export to `apps/forge-admin/web/src/spec/admin-schema.json` with CI drift gate. Evolution policy in `docs/STABILITY.md`.
- Product frontend layers inside `apps/forge-admin/web`: `src/spec` (schema contract) → `src/admin` (HTTP/auth/resources/i18n + Refine adapters) → UI; `src/shell/manifest.ts` schema checksum wiring.
- `scripts/check-admin-frontends.mjs` consistency gate (checksum, menu/component keys, resource mapping, i18n parity, single-web layout) plus fixture regression under `scripts/fixtures/admin-frontends-missing-key`.
- Platform foundation contracts: `forge-contracts`, process roles, verified
  OpenAPI from route metadata, `forge-config` (typed multi-source config +
  `SecretString`), and `forge-testkit` (`TestApp` / `TestClock` / `TestTrace`).
- First-class Modules live under `crates/modules/`: core system/task/storage,
  business orders/CRM, and profile health/worker.
- Auth adapters and MFA: secure API keys, OIDC+PKCE (`forge-auth-oidc`), TOTP + recovery codes, WebAuthn RP subset, invitations, optional SAML assertion validator (`forge-auth-saml`).
- `docs/PLATFORM-CONTRACTS.md` — contract levels, extension API compatibility, and CI dependency policy; `scripts/check-dep-edges.*` extended for contracts/kernel/extension-api bans.
- Single product UI: Ant Design Pro at `apps/forge-admin/web` (`:5180`) covering login/captcha, dynamic menus, RBAC, i18n, system pages, orders/CRM, XLSX, recycle bin, batch delete, optimistic lock, notifications, tabs and themes.
- `pnpm` workspace scoped to `apps/forge-admin/web`; root `dev`/`lint`/`typecheck`/`test`/`build`/`check:admin-frontends` scripts.
- Deploy image `deploy/Dockerfile.web` + `deploy/nginx-spa.conf`; compose service `web` on `:5180`.
- `scripts/dev-admin-stack.sh` (disposable Postgres + API + Vite `:5180`), `scripts/e2e-admin.sh`, and `scripts/check-frontend-isolation.sh`.
- `docs/FRONTENDS.md` product frontend layout conventions.

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- **Product-first frontend layout:** removed multi-shell `web-*` templates and root `packages/admin-*` / `@forge/admin-*` workspace packages; Admin contract/runtime now lives inside `apps/forge-admin/web/src/{spec,admin}` as a single frontend package (mainstream single-product SPA practice).
- Ant Design Pro UI rebuilt: light/dark + compact themes, theme drawer, command palette, breadcrumb topbar, multi-tabs, charts dashboard, config-driven CRUD, tree menus/depts, role→menu assignment, user password reset.
- CI frontend gate uses workspace `pnpm install --frozen-lockfile` + lint/typecheck/test/build + `check-admin-frontends` for the single product web.
- Isolation checks forbid root `packages/`, legacy `@forge/admin-*` imports, and resurrected `web-*` shells.
- Ownership clarified: `crates/modules/` = first-class Modules;
  `crates/runtime/` and `crates/adapters/` = capability behavior/drivers;
  `apps/forge-admin/` = Admin Profile (`server` + `web`).

### Fixed

- Workspace `clippy -D warnings` clean-up across contracts/config/web/auth/data/extensions (including WebAuthn finish args as structs, FilterExpr `Not` trait, TomlSource rename).
- Login captcha no longer depends on the unlicensed `captcha` crate; Forge-owned PNG renderer uses `image`/`rand`/`base64`.
- PG job-queue integration tests no longer flake under parallel workers (in-test mutex + `ci-pg.sh --test-threads=1`).
- Regenerated drifted `apps/forge-admin/web/src/spec/admin-schema.json` (+ generated types).
- `CorsMiddleware::allow_origin("*")` now panics; session cookie `Secure` auto-enables when `FORGE_PUBLIC_URL` is `https://`.
- `security-audit` secret scan no longer treats AWS documentation access-key fixtures (`…EXAMPLE`) as committed secrets; advisory-DB network fetch failures soft-skip instead of failing the whole gate.
- Threat-model CSRF section aligned with Cookie SPA reality (`forge_session` + SameSite=Lax); Node engines relaxed to `>=20` while support/CI stay on 20/22.
- CRM soft-delete list bound `deleted` as TEXT → Postgres `boolean = text` 500; providers now type `deleted`/`version`.
- Duplicate usernames returned 500; now 409 conflict with a localized message.
- System resources hid all create/edit/delete buttons because `resource/action` access checks 404; shells now evaluate explicit permission codes.
- Direct URL loads raced back to the dashboard before menus resolved (TabKeepAlive/TabProvider).
- Monitor CPU progress text overflow, menu tree column squeeze, duplicate list-view buttons, favicon 404, antd/vue deprecated prop warnings.


### Removed

- `forge generate` / `--wire` codegen path (`forge new app` remains).
- Duplicate Admin SPA `examples/golden-path/ui` and overlapping example `examples/basic-api`.
- Orders Refine create/edit/show multi-route special cases (`App` resources, `tab-context`, registry keys).
- Legacy `localStorage.forge_token` cleanup shim.

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- `CrudTable` owns soft-delete / Excel / batch-delete / optimistic version; `orders.tsx` is a thin config like CRM.
- Completed i18n plans moved to `docs/archive/superpowers/`.

### Added

- `docs/STANDARDS.md` + `AGENTS.md` + `.cursor/rules/forge-standards.mdc` — AI/human norms; `scripts/check-standards.{ps1,sh}` in CI.
- Audit list filters (`resource_id` / `action` / `actor_user_id`) + CSV/JSON export in UI.
- Job dead-letter `requeue` / `discard` (queue trait + task plugin routes + Jobs UI).
- Optional PG integration gate: `scripts/ci-pg.sh` (honors `FORGE_DATABASE_URL`).
- Welcome notification seed for admin bell.
- `apps/forge-admin/plugins/forge-plugin-crm`: 5-table CRM business plugin (customers/contacts/opportunities/activities/products) with plugin migrations, menus, UI, host feature `crm`.
- Deeper OpenAPI catalog (`apps/forge-admin/server/src/openapi_catalog.rs`) with CRM/entity schemas and documented resource CRUD.

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- Workspace layout: `crates/{kernel,runtime,adapters,plugins,umbrella,tools}`; product docs under `docs/`; research archived to `docs/archive/`; deploy assets under `deploy/`; golden-path UI nested at `examples/golden-path/ui`.
- Merge six kernel crates into single `forge-kernel` (`core` / `di` / `lifecycle` / `module` / `config` / `context` modules); imports are `forge_kernel::*`.
- Rename capability crate `forge-admin` → `forge-admin-runtime` (product host remains `apps/forge-admin`, package `forge-admin-server`).
- Split plugin ownership: `crates/plugins` keeps only `forge-plugin-api`; product builtins live under `apps/forge-admin/plugins/`; business/sample plugins under repo-root `plugins/` (orders is optional host feature `orders`).
- Roadmap reframed: standards + AI delivery over codegen wizards as the primary extension model.

### Added

- `examples/golden-path/ui`：Refine 管理后台（登录 + Notes/Orders/Audit，对接 `:3010`）
- `forge-auth/jobs`：`DirectoryJobActorValidator`（UserDirectory 重校验 JobActor）
- OpenAPI：`with_bearer_auth` / `with_error_envelope` / `OperationDoc::bearer_auth`
- CLI：`forge generate resource ... --wire`（按 `// forge:wire-*` 标记接线）
- CLI：`new app --out` 在仓库外生成独立项目，不再污染 workspace.members
- 约束重评：解锁 Jobs↔Auth 适配器；CSRF 改为 Bearer 不适用；见 ROADMAP / ADR-028

### Removed

- 死公开面：`BuiltModules` / `into_built`、`ServiceHandle`、`AgentRunContext`、`set_audit`、
  未接线的 `*Contribution` / `BoundedTrace` / `ObsSpan` 族
- 冗余脚手架：`scripts/new-app.ps1`、`apps/smoke-demo`、`apps/audit-demo`、`examples/admin-api`
  （多入口由 `golden-path` 覆盖；脚手架统一 `forge-cli new app`）
- 伞形 feature `auth-argon2`（Argon2 现为 `forge-auth` 必选依赖）

### Changed

- `forge.module.mall` is now independent of `forge.module.distribution`; the
  `module-mall` host feature enables `forge-module-mall/postgres` instead of
  pulling distribution. The former toy `mall_order`/accrual projection and the
  distribution commission tab were removed.
- Replaced every historical Host/Module migration with a single
  `schema-baseline` per ledger owner. The canonical ledger is
  `forge_schema_migrations`; old `forge_migrations` / `forge_plugin_migrations`
  ledgers are not read. The legacy `forge_roles.permissions` column and its
  one-shot RBAC data seeder are gone.
- Admin list endpoints accept only `pagination[page]`, `pagination[pageSize]`,
  `q`, `filters[i][...]`, and `sorters[i][...]`. `_start` / `_end` / `_limit` /
  `start` / `offset` / `limit` / `_sort` / `_order` / `sort` / `order` now fail
  with HTTP 400.
- Upgraded the Admin web shell to Ant Design 6, `@ant-design/icons` 6,
  ProComponents 3, Vite 8, Vitest 5, and TypeScript 6. The React 19 Ant Design
  5 patch was removed.

- `MemoryNotesStore` 委托 `MemoryJsonStore`，去掉重复 CRUD 实现
- `basic-api` 用 `Arc<dyn Executor>` 消掉 Memory/Postgres 双份业务逻辑
- Entry 闸：优先 `ResourceDefinition::entries`；`require_entries` 标明为全局策略

### Security

- Admin 审计读取需 `audit.read`，并按资源访问 / record scope / 字段投影过滤
- 写路径执行字段权限（拒绝 mass assignment）；PATCH/PUT 基于未投影行合并，不再抹掉隐藏列
- 登录 `entry` 必须落在用户 `allowed_entries`（不可客户端自选提权）
- PG 行解码按 `INT2/INT4/NUMERIC/UUID/TIMESTAMPTZ` 等分类型读取
- Internal/DI 错误对客户端脱敏；golden-path 登录路由挂限流
- Admin 字段 allow-list 改为 fail-closed；过滤/排序/写入仅接受安全标识符
- PG session token 以 SHA-256 摘要落库；登录不再区分禁用/删除/密码错误
- RateLimit 429 返回 `Retry-After`；请求体读取 10s 超时（408）

### Reliability

- Jobs：`FnJobActorValidator` 可对照目录重校验；PG 队列 lease + 退避 + 死信表
- Migration：PG advisory lock + DDL/版本同事务（尽力）
- 内存事务：generation 冲突时拒绝后提交，避免整表覆盖丢写
- Shutdown：模块 hook 先于 DI shut_down；强制清理带二次超时
- Cancel / ShutdownCoordinator：subscribe-before-check，避免丢通知挂死
- Memory/File 队列：持久化 pending/leased 状态、租约过期回收、指数退避、死信；
  File 重启后可恢复，单进程使用（多进程用 PG）
- 长任务自动续租：Worker 每 `lease/2` 心跳 `renew`；PG 队列校验 `locked_by`，
  租约丢失的旧 worker 不能 complete/abandon
- FileJobQueue 文件格式含 lease 状态；旧格式需清空或迁移（0.1 无兼容层）
- SIGTERM 与 Ctrl-C 均触发优雅关闭；请求体读取带超时
- 静态路由优先于 `{param}` 路由；`Query<T>` 支持 bool/int/百分号解码
- 审计 ID 改为 UUID；PG 审计写入失败改为 `tracing::error!`
- CLI 资源/字段名拒绝路径穿越与元字符；`new app` 无 workspace 时生成独立项目

### Fixed

- Query `?limit=20` 数值/布尔强制转换；百分号解码
- golden-path 默认监听 `3010`（与 README 一致）
- CI：clippy `-D warnings`、dep-edges、`--all-features`
- CI：golden-path HTTP smoke（登录 / 数据范围 / 审计 403 / 入口越权 403）
- Admin 过滤按列类型绑定（BOOLEAN/BIGINT），NULL 使用 SQL 字面量
- CLI 复数修正（`category` → `categories`）

### Historical notes (pre-tag; not a released `v0.1.0`)

Early demo-era notes (2026-11). The annotated `v0.1.0` tag is reserved for
Plan 0 Final Checkpoint — do not treat this subsection as a shipped release.

- Kernel：DI / Lifecycle / Module / Config / Context
- Runtime：Web、Data、Auth、Admin、Agent、Jobs（Module 世界观；非 Extension）
- Adapters：Axum、Postgres、可选 OTLP（`forge-obs`）
- CLI：`forge new app`（可选）；`forge generate` 已移除
- 黄金路径 `golden-path`：Auth + AdminRuntime CRUD + Access + Audit + OpenAPI
- Admin：Scope→SQL、字段权限、写审计、list 分页过滤排序、Entry 闸
- Jobs：`PgJobQueue`、`JobActor` 发起人快照
- CI：fmt / test / Postgres 集成测 / dep-edges

API 稳定性分级见 `docs/STABILITY.md`。
