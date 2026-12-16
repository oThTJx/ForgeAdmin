> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Admin Platform Completeness Implementation Plan

> **Superseded (WebAuthn Q4):** Login-assertion deferral is revoked by
> [`2026-12-07-enterprise-auth-tenancy-design.md`](../specs/2026-12-07-enterprise-auth-tenancy-design.md).
> Treat Q4 Beta/no-assert acceptance as historical.
>
> **Superseded (tenancy):** `FORGE_TENANT_MODE=required|off` in this plan means
> `multi|single` ([ADR-031](../../ADR/031-foundational-multi-tenancy.md)).

> **For agentic workers:** REQUIRED SUB-SKILL: Use `executing-plans` for inline execution. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make every enabled Forge system and module functionally complete, logically explicit, closed-loop, operable, maintainable, and controllable — proven by tests and CI, not by "it starts".

**Architecture:** A six-phase program. Phase 0 makes safety defaults, tenant mode, payment/notification integrity, and CI evidence truthful. Phase 1 closes system/task/storage. Phase 2 closes messaging/integrations/member, including recipient resolution, live channels, and payment settlement. Phase 3 closes orders/CRM as reference modules, AI, and distribution/mall/affiliate as product modules. Phase 4 closes frontend coverage and day-2 operability. Phase 5 ships release evidence. **Capability** tasks (modules/runtime/UI) follow the Capability Closure Contract (spec §2). **Platform** tasks (CI, docs-claims, backup, release) are gates — they prove CCC Evidence, they are not CCC slices themselves.

**Tech Stack:** Rust 2021, Tokio, Axum adapter, Postgres/sqlx, inventory, serde_json; React 18, TypeScript, Ant Design Pro, Vitest, Playwright; PowerShell/bash CI twins; Postgres 15/16, Node 20/22, pnpm 11.22.

**Spec:** `docs/superpowers/specs/2026-12-06-platform-completeness-design.md`

**Status:** Plan amended (计划审查 2026-12-06) + implementation on `master` /
release evidence still deferred. Phases 0–4 capability slices landed in 10
topical commits after `d0f68b0`. Follow-up gate remediation (clippy `-D warnings`,
fmt LF, MSRV **1.88**, frontend typecheck/test, realtime DI, dict `type_code`,
mall single-write, WebAuthn Beta copy, CI strip/PG/`pwsh`, **Task 35
page→OpenAPI matrix**) is in the working tree. **Not** release-proven: full
`ci.sh` / backup / e2e / security-audit / human sign-off remain open. Do **not**
mark Final Checkpoint or tag `v0.2.0` until Preflight evidence is green. See
**Plan defects P1–P8** under Decisions.

## Global Constraints

- Five nouns only: Module / Bundle / Profile / Seam / Contribution. No Extension/plugins/capabilities.
- Single product frontend `apps/forge-admin/web`; no second SPA, no ORM, no embedded Temporal History, no mini Langfuse.
- `AdminResourceSpec` is Stable v1: additive only; breaking changes need `ADMIN_SPEC_VERSION` bump + ADR + CHANGELOG.
- Migrations 1..N are frozen; new behavior uses new versions; checksums never edited.
- Profile enable without Cargo feature fails at boot; no silent module skip.
- Every behavior change starts with a failing test (RED before GREEN). Prefer one atomic commit per task; when WIP already spans domains, split into topical commits that each leave focused tests green (do not require a full `ci.sh` pass between every task).
- Phase / Final checkpoints leave `scripts/ci.sh` runnable. Do not add a gate the plan does not also make runnable on Linux and Windows.
- No dry-run bypass off loopback; tenant mode is fail-closed; peppers/secrets have no usable defaults.
- Docs may not claim a gate, test, or capability that the plan does not execute or implement.
- New module tests go under `<crate>/tests/`; inline tests are not a substitute for behavior suites.

## Task Execution Template

Every task, including the compact Phase 1–5 cards, runs the same loop:

1. Write the failing tests named in the task.
2. Run the focused command and confirm RED.
3. Implement the minimal change that satisfies the contract and constraints.
4. Run the focused tests, then the crate/workspace gate named in the task.
5. Update the runbook/doc line for the capability.
6. Commit the task as one atomic change.

## Review Focus

- A scoped admin cannot escalate by editing a role or a user; the server rejects the write with a stable error code, not just the UI hiding it.
- A retried/double-clicked campaign send produces one campaign and one delivery per recipient; email/SMS deliveries actually have a usable address, or the channel is visibly disabled.
- A WeChat Pay/Alipay notification moves exactly the matching order to `paid`; ciphertext, `trade_status`, and enqueue failures are visible and retryable.
- A failed job can be diagnosed and recovered from the UI (retry/dead-letter) without SQL; the same holds for a failed campaign delivery and an expired upload intent.
- Enabling an optional module (mall/distribution/member/AI) yields no dead menu, missing page, or API 404; disabling it yields no orphan page.
- An upgrade from the current `v0.1` database and schema checksum succeeds without data loss or manual SQL.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Tenant enforcement breaks existing rows or boot | High | New nullable columns + backfill migration; preflight only when `FORGE_TENANT_MODE=required`; deny-by-default test matrix |
| Payment/fan-out changes duplicate or lose settlement | High | Claim + enqueue in one transaction; idempotency key bound to payload; replay test with duplicate webhook |
| CI growth makes `ci.sh` unusable (>45 min) | High | Split frontend/PG/e2e into jobs with caches; keep `ci.sh` aggregate but bounded; per-task focused gates |
| Reference modules (orders/crm) drift into full vertical scope | High | Spec Q2 decision gate; Phase 3 fixes lifecycle/relations only, no payments/inventory |
| Product modules (distribution/mall/affiliate) ship with placeholder pages or dual stores | High | Default-off features + profile assertion + enablement e2e; strip matrix; one persistence path per module |
| Docs/gates drift again | Med | Phase 0 Task 8 adds a docs-claim gate and CI line mapping; each phase updates docs in the same task |
| Migration checksum or schema drift during UI work | High | Schema export + checksum update in same commit; migration checksum test per task |

## Decisions (2026-12-06)

| # | Decision | Task |
|---|---|---|
| Q1 | **Tenant optional**. Default off; required mode needs `tenant_id` or an explicit `FORGE_TENANT_UNSCOPED_ALLOW` entry with boot warning; otherwise fail closed. No CRM/mall tenant columns. Docs/UI label single-tenant modules. | Phase 0 Task 3 |
| Q2 | **orders/crm stay reference** (Reference-Complete): fix correctness, relations, minimal status loop, tests; no order items, inventory, refunds, CRM automation/merge. | Phase 3 Tasks 23–26 |
| Q3 | **distribution/mall/affiliate become product modules**: provider/router/real page/persistence/authz/audit; default off is allowed, enablement path must be complete. | Phase 3 Tasks 29A–29C |
| Q4 | **WebAuthn downgraded to Beta**: keep enroll/revoke/status; remove MFA promise; login remains TOTP/recovery. Rationale: assertion ceremony + browser e2e cost exceeds value now; presenting it as MFA is misleading. | Phase 1 Task 10 |
| Q5 | **Demo data behind `FORGE_SEED_SAMPLES=1`**; admin/menu seeds remain default. | Phase 0 Task 8 |
| Q6 | **MSRV raised to 1.88** (matches `home 0.5.12` floor + `Cargo.toml` + CI). `storage-s3`/all-features still needs stable/`aws-sdk-s3` (document feature floor ~1.94.1 when enabled). | Phase 0 Task 6 |
| Q7 | **Superseded by ADR-027**: WeChat v3 `resource` decryption + `out_trade_no`/amount; Alipay `trade_status` + amount; verified callbacks fail closed without keys; claim+enqueue atomic; admin-visible events. Payment has no dry-run settlement path. | ADR-027 / payment architecture implementation |

### Plan defects (review 2026-12-06) — amend before further execution

| # | Defect | Fix in this revision |
|---|---|---|
| P1 | Task 2 invented `validate_role_write` / `CatalogFuture` while Task 0 already named the real APIs | Task 2 interfaces → `validate_role_permissions` / `validate_user_mutation` |
| P2 | Task 4 WIP and Task 19 both claimed WeChat decrypt / Alipay `trade_status` / atomic enqueue | Task 4 = verify-by-default + skew + duplicate id; Task 19 = decrypt, amount, claim+enqueue, admin events |
| P3 | Task 7 said remove host `resource_definition` bypass but only named orders; OpenAPI still harvested messaging via free fn | Task 7 requires Contribution-only harvest for **all** modules incl. messaging; code must match |
| P4 | Phase 1–5 cards skip the Task Execution Template (no named RED tests / steps) | Compact cards are **acceptance**; expand to named tests before executing a card; do not treat prose as done |
| P5 | Task 35 left page→OpenAPI matrix “optional”, contradicting spec C12 / CCC UI | Matrix is **required** before Final Checkpoint (not optional residual) |
| P6 | Spec Decision Q6 mapped to C12 (frontend) | Spec amended → §5 compat; plan already pointed at Task 6 |
| P7 | Plan journal (Task 0 + WIP callouts) mixed bootstrap with product work | Task 0 remains one-shot bootstrap only; new work starts at Task 1+ without re-opening WIP archaeology |
| P8 | Docs claimed dry-run “default on” while kernel defaults off | UPGRADING aligned with CONFIGURATION / INTEGRATIONS |

---

## Phase 0 — Truth and Safety (P0/P1)

### Task 0: Reconcile the in-flight remediation

**Files:** review the current `git diff` and untracked files, especially `crates/kernel/forge-kernel/src/dev_mode.rs`, `crates/modules/forge-module-system/src/authz_guard.rs`, `crates/modules/forge-module-orders/src/payment_job.rs`, `crates/runtime/forge-web/src/middleware.rs`, `scripts/ci.sh`, `rustfmt.toml`, and the modified module routes.

**Interfaces:** retain current member/security interfaces (`sms_dry_run`, `oauth_dry_run`, `assert_safe_for_bind`, `validate_role_permissions`, `validate_user_mutation`) unless a test proves them wrong. Payment interfaces are superseded by ADR-027.

- [ ] **Step 1: Snapshot** `git status --short` and `git diff --stat` into the task notes; list every hunk as `keep`, `complete`, or `revert`.
- [ ] **Step 2: Run** `cargo test -p forge-kernel dev_mode`, `cargo test -p forge-module-system authz_guard`, `cargo test -p forge-jobs`, `cargo test -p forge-module-orders`.
- [ ] **Step 3: Complete the missing wiring** of already-written helpers (boot `assert_safe_for_bind`, tenant preflight, webhook timestamp/enqueue) rather than re-implementing them.
- [ ] **Step 4: Regenerate** `admin-schema.json` + `generated.ts` + `registry.tsx` if any spec changed; update checksum.
- [ ] **Step 5: Split and commit** the WIP into logical commits (safety defaults, authz, tenant, payment, CI); revert anything that cannot be tested.

### Task 1: Member auth dry-run is opt-in and safe

> WIP: dry-run already routes through `forge_kernel::dev_mode` (default off, loopback-gated) and `dev_hint` is gone. Verify boot calls `assert_safe_for_bind`, then finish persistence/limiter/tests.

**Files:**
- Modify: `crates/modules/forge-module-member/src/store.rs` (`sms_dry_run`, `oauth_dry_run`)
- Modify: `crates/modules/forge-module-member/src/auth.rs` (remove `dev_hint`, generic errors)
- Modify: `apps/forge-admin/server/src/config.rs` (`AppConfig::validate` non-loopback guard)
- Modify: `apps/forge-admin/server/src/wiring/http.rs` (use validated flag if needed)
- Modify: `deploy/compose.yml`, `.env.example`
- Test: `crates/modules/forge-module-member/tests/auth_defaults.rs`, `apps/forge-admin/server/src/config.rs` unit tests

**Interfaces:**
- `pub fn sms_dry_run_from(raw: Option<&str>) -> bool` → `true` only for `1|true|yes`; default `false`.
- `pub fn oauth_dry_run_from(raw: Option<&str>) -> bool` → same.
- `AppConfig::from_env_with(mode)` rejects dry-run when `!is_loopback_host(&listen.host)` unless explicitly `1` (validation already lives here; do not add a second validator).
- Error text: `"FORGE_SMS_DRY_RUN/FORGE_OAUTH_DRY_RUN are loopback-only"`.

- [ ] **Step 1: Write failing tests** for `None/0/1` parsing and non-loopback rejection.
- [ ] **Step 2: Run** `cargo test -p forge-module-member --test auth_defaults` and `cargo test -p forge-admin-server --lib config::` → FAIL.
- [ ] **Step 3: Implement** new defaults; delete `dev_hint`; validate before bind.
- [ ] **Step 4: Update** `.env.example` and `deploy/compose.yml` with explicit `FORGE_SMS_DRY_RUN=0`, `FORGE_OAUTH_DRY_RUN=0`.
- [ ] **Step 5: Run** tests → PASS.
- [ ] **Step 6: Commit** `fix(member): make auth dry-run opt-in and loopback-only`.

### Task 2: Role and user writes cannot escalate

> WIP: `authz_guard.rs` exists with unit tests. Extend it to role deletion resync, role-menu rights, and dept-scoped user lists; add HTTP-level tests.

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/system.rs` (`save_role`)
- Modify: `crates/modules/forge-module-system/src/routes/users.rs` (`update_user`)
- Modify: `crates/modules/forge-module-system/src/catalog.rs` (permission catalog read)
- Test: `crates/modules/forge-module-system/tests/role_guard.rs`, `tests/user_guard.rs`

**Interfaces:** (keep names from Task 0 / `authz_guard.rs` — do not invent a second API)
- `validate_role_permissions(actor, published_codes, requested)` rejects `"*"` (unless actor holds `"*"`), unknown codes, and codes the actor lacks.
- `validate_user_mutation(UserMutationCheck { … })` rejects self role/status escalation, target permissions ⊄ actor, and protected attr writes (`tenant` / `dept_scope` / `perm_version`).
- Grantable catalog for writes comes from the published permission list (exclude inventing codes); do not overload the module-local `permission_codes()` seed helper.

- [ ] **Step 1: Write failing tests** for wildcard, unknown code, subset violation, self role change, tenant attr write.
- [ ] **Step 2: Run** `cargo test -p forge-module-system --test role_guard --test user_guard` → FAIL.
- [ ] **Step 3: Implement** validators; return `403` with stable reason codes; audit role grant/revoke with before/after.
- [ ] **Step 4: Run** tests → PASS.
- [ ] **Step 5: Commit** `fix(system): enforce permission subset and self-escalation guards`.

### Task 3: Tenant mode is optional and fails closed

> Decision Q1: tenant is an **optional** mode. Do not add CRM/mall tenant columns. The preflight must require either a `tenant_id` field or an explicit unscoped allowlist entry with a boot warning; otherwise fail closed.
>
> WIP: `apply_tenant` already returns `RecordScope::None` and a preflight exists (with hard-coded prefixes). Replace the prefix skip with an explicit allowlist.

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/policy.rs` (`apply_tenant`)
- Modify: `apps/forge-admin/server/src/wiring/admin.rs` (preflight + allowlist)
- Modify: `apps/forge-admin/server/src/config.rs` (`FORGE_TENANT_UNSCOPED_ALLOW`)
- Modify: `apps/forge-admin/server/src/wiring/enterprise_auth.rs` (no `"default"` fallback)
- Modify: `crates/modules/forge-module-orders/src/lib.rs` (write tenant only when the spec is tenant-scoped)
- Modify: `.env.example`, `docs/CONFIGURATION.md`, `docs/ops/MULTI-TENANCY.md`, UI labels for single-tenant modules
- Test: `crates/runtime/forge-admin-runtime/tests/tenant_fail_closed.rs`, `apps/forge-admin/server/tests/tenant_preflight.rs`

**Interfaces:**
- `pub fn validate_tenant_resources(specs: &[AdminResourceSpec], allowlist: &[String]) -> Result<(), TenantConfigError>`
  - accept a spec when it declares `tenant_id`, or its id is in `allowlist` (warn at boot);
  - reject otherwise with the resource id.
- `apply_tenant` returns `RecordScope::None` when the field is absent.
- `fn tenant_from_principal(principal: &AdminPrincipal) -> Result<String, AuthzError>`; missing attr is an error; called only for tenant-scoped resources.

- [ ] **Step 1: Write failing tests** for CRM without tenant (boot error), CRM in allowlist (boots with warning), missing tenant attr (403), orders tenant write.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** allowlist preflight + deny; remove prefix skip and `"default"` fallback.
- [ ] **Step 4: Label** unscoped modules in docs/UI as single-tenant; no CRM migration.
- [ ] **Step 5: Run** runtime + server tests → PASS.
- [ ] **Step 6: Commit** `fix(tenancy): optional mode with explicit unscoped allowlist`.

### Task 4: Payment webhooks verify by default

> **Scope boundary (P2):** this task = dry-run default off, signature/timestamp verify, duplicate event id short-circuit. **Do not** implement WeChat `resource` decrypt, Alipay `trade_status`/amount, or atomic claim+enqueue here — that is Task 19 (Q7).

**Files:**
- Modify: `crates/modules/forge-module-integrations/src/webhooks.rs`
- Modify: `crates/modules/forge-module-integrations/src/lib.rs`
- Test: `tests/payment_settlement.rs` (canonical suite; do not require a separate `webhook_verify.rs` filename)

**Interfaces:**
- Payment settlement has no dry-run switch; ADR-027 requires verified callbacks and query reconciliation.
- Webhook call sites use `verify_wechat_pay_v3(...)` / `verify_alipay_rsa2(...)` when not dry-run; `PAYMENT_TIMESTAMP_SKEW_SECS` is the single time-window source.
- Duplicate event id → success without side effects.

- [ ] **Step 1: Write failing tests** for unsigned, stale timestamp, duplicate id.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** defaults + verification; dry-run only loopback + explicit flag.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `fix(integrations): verify payment webhooks by default`.

### Checkpoint: after Tasks 1–4

- [ ] Member dry-run, escalation, tenant, and webhook regression tests pass.
- [ ] No non-loopback dry-run path remains.
- [ ] Human review before continuing.

### Task 5: AI provider egress is guarded

> WIP: `/test` validates the URL, but save/runtime paths do not, redirects remain enabled, and DNS/private-range checks are incomplete. Move validation to write + shared client.

**Files:**
- Modify: `apps/forge-admin/server/src/http/ai_policy.rs`
- Create: `apps/forge-admin/server/src/http/egress.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai.rs`
- Test: `apps/forge-admin/server/tests/ai_provider_ssrf.rs`

**Interfaces:**
- `pub fn validate_provider_base_url(raw: &str) -> Result<Url, EgressError>` rejects non-http(s), userinfo, loopback/private/link-local/metadata, non-default ports unless allowlisted.
- `pub fn guarded_client() -> reqwest::Client` disables redirects and sets connect timeout.
- Validate on write and re-validate on `/test`.

- [ ] **Step 1: Write failing tests** for `127.0.0.1`, `169.254.169.254`, `10.0.0.1`, `file://`, redirect.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** validation + guarded client; never send the vault key to an unvalidated URL.
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `fix(ai): validate provider egress and disable redirects`.

### Task 6: CI is truthful and runnable

> Claimed: `rustfmt.toml` Unix, `ci.sh` runs `pnpm test`, clippy fixes landed in WIP.
> Q6 restored: raise MSRV to **1.88** (original upgrade decision; `home 0.5.12` requires it).

**Files:**
- Modify: `rustfmt.toml` (`newline_style = "Unix"`)
- Modify: `crates/runtime/forge-web/src/middleware.rs` (clippy `question_mark`)
- Modify: `docs/SUPPORTED-VERSIONS.md`, `.github/workflows/ci.yml` (MSRV **1.88**)
- Modify: `scripts/ci.sh`, `scripts/check-standards.ps1`, `scripts/ci-pg.sh`
- Modify: `apps/forge-admin/web/package.json` only if scripts are missing

**Interfaces:**
- Matrix: Rust `1.88` + `stable`, Postgres 15/16, Node 20/22.
- `workspace.package.rust-version = "1.88"`; MSRV job = default features. `--all-features` on stable when `storage-s3` pulls `aws-sdk-s3` (feature floor ~1.94.1).
- `ci.sh` runs `cargo fmt --all --check`, clippy `-D warnings`, `pnpm --filter forge-admin-web test`, `check-strip-matrix`, and `ci-pg.sh` fails when `CI=true` and `FORGE_DATABASE_URL` is unset.
- No script invokes `powershell` when only `pwsh` exists.

- [ ] **Step 1: Reproduce** fmt and clippy failures; record output.
- [ ] **Step 2: Change** newline style; run `cargo fmt --all`; fix clippy.
- [ ] **Step 3: Raise MSRV to 1.88** (Q6); document `storage-s3` feature floor on stable.
- [ ] **Step 4: Fix Linux path** and add frontend/strip/PG enforcement.
- [ ] **Step 5: Verify** fmt, clippy, `pnpm test`, bounded `ci.sh` → PASS.
- [ ] **Step 6: Commit** `ci: make the release gate truthful on Linux and Windows`.

### Task 7: Contribution and job registration fail closed

> WIP: `JobRegistry::register` already rejects duplicates and `JobQueueSlot` is now inserted by the host. Finish required-vs-optional contribution slots, host free-function removal, and the duplicate `demo.echo` cleanup.

**Files:**
- Modify: `apps/forge-admin/server/src/wiring/modules.rs` (required vs optional slots)
- Modify: `crates/runtime/forge-jobs/src/job.rs` (`register` returns `Result`)
- Modify: `crates/modules/forge-module-task/src/lib.rs`, `crates/modules/forge-module-worker/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/http.rs`, `openapi_catalog.rs`
- Test: `apps/forge-admin/server/tests/contribution_fail_closed.rs`

**Interfaces:**
- `fn take_required<T: Send + Sync + 'static>(&mut self, slot: &str) -> Result<T, AssemblyError>` for Router / AdminResource / Migration / JobHandler; Menu/Permission optional.
- `JobRegistry::register(...) -> Result<(), JobError>` returns `DuplicateJob(name)`.
- Host / OpenAPI / schema export read **only** `AdminResourceContribution` (incl. messaging). No `resource_definitions()` / `resource_definition()` harvest bypass in `openapi_catalog` or host wiring. Module-internal helpers may still build the same specs for `Module::register`.

- [ ] **Step 1: Write failing tests** for missing Router/Resource, duplicate job, host spec equality.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** required slots + duplicate rejection; remove bypass.
- [ ] **Step 4: Run** `cargo test -p forge-admin-server --tests contribution` + `cargo test -p forge-jobs` → PASS.
- [ ] **Step 5: Commit** `fix(assembly): fail closed on missing contributions and duplicate jobs`.

### Task 8: Seeds, docs, and gates tell the truth

**Files:**
- Modify: `apps/forge-admin/server/src/database/seeders/mod.rs`, `config.rs` (`FORGE_SEED_SAMPLES` default off)
- Modify: `docs/TESTING.md`, `docs/ROADMAP.md`, `docs/AI-PLATFORM.md`, `docs/ops/BACKUP.md`, `docs/ops/INTEGRATIONS.md`, `docs/ops/MULTI-TENANCY.md`, `bundles/README.md`
- Create: `scripts/check-docs-claims.mjs`
- Test: `apps/forge-admin/server/tests/seed_defaults.rs`, docs-claim fixture

- [ ] **Step 1: Write failing tests** for default seed registry and docs-claim fixture.
- [ ] **Step 2: Run** → FAIL.
- [ ] **Step 3: Implement** opt-in sample seeding; correct docs.
- [ ] **Step 4: Wire** `check-docs-claims` into `ci.sh`.
- [ ] **Step 5: Run** → PASS.
- [ ] **Step 6: Commit** `docs: align claims and gate sample seeding`.

### Checkpoint: after Tasks 1–8

- [ ] Security regression tests pass.
- [ ] fmt/clippy pass on the release toolchain.
- [ ] Frontend tests, schema drift, strip matrix, PG integration run in CI.
- [ ] No P0/P1 from the 2026-12-06 review remains open.
- [ ] Human review before Phase 1.

---

## Phase 1 — System, Task, Storage Closure

> **Execution note (P4):** Tasks 9–35 are acceptance cards. Before implementing a card, expand it to the Task Execution Template (named failing tests → RED → minimal fix → focused gate → docs line → commit). Do not mark a card Complete from prose alone.

### Task 9: User lifecycle is operable end to end

**Files:** `crates/modules/forge-module-system/src/routes/users.rs`, `system/src/routes/mod.rs` (login logs/lockout), `system/src/routes/system.rs` (dict/role/menu), `apps/forge-admin/web/src/pages/crud-page.tsx`, `web/src/admin/resources/overrides.ts`, `tests/user_lifecycle.rs`.
**Acceptance:** create → assign role → disable → revoke session → audit shows each step; reset password; profile edit; login logs filter and lockout visibility; **every system mutation (user/role/dept/menu/dict/param) writes audit**; deleting a role resyncs holders and revokes sessions; dept-scoped admins see scoped users; role-menu assignment affects navigation; dict-item UI sends `type_code`. **Tests:** happy path + session invalidation + denial + lockout query + audit rows + role-delete revoke + dict-item payload.

### Task 10: Secure attributes and MFA posture

**Files:** `system/src/routes/users.rs`, `system/src/lib.rs`, `system/src/routes/mfa.rs`, `docs/ops/ENTERPRISE-AUTH.md`, `web` profile/security page, `tests/security_surface.rs`.
**Acceptance (Q4: Beta downgrade):** `tenant`, `dept_scope`, `perm_version` not writable; role changes require superset; WebAuthn keeps enroll/revoke/status but is labelled **Beta / not enforced at login**, and the login flow never treats it as an MFA factor; API keys require explicit scopes or a documented full-permission warning, TTL selection, and revoke. **Tests:** attr write denied; WebAuthn is not offered as an MFA challenge; expired key rejected; unscoped key warning.

### Task 11: Audit is queryable and exportable server-side

**Files:** `admin-runtime/src/provider.rs`, `system/src/routes/mod.rs`, `web/src/pages/audit.tsx`, `tests/audit_export.rs`.
**Acceptance:** server-side pagination (`limit/offset/total`), full filtered CSV/JSON export, retention config; no 500-row client cap. **Tests:** pagination boundaries, export count, scope/tenant filtering.

### Task 12: Configuration surfaces are complete and validated

**Files:** `apps/forge-admin/server/src/http/handlers.rs`, `system/src/routes/mod.rs` (dicts/params), `web/src/pages/dicts.tsx`, `params.tsx`, `web/src/admin/menu/tree.ts`, `scripts/check-admin-frontends.mjs`, `tests/menu_coverage.rs`, `tests/dict_params.rs`.
**Acceptance:** every enabled menu `component_key` resolves to a page; unknown key fails CI and shows a safe fallback; dict type/item and params CRUD have typed validation and cache invalidation observable; monitor/server page loads for permitted roles. **Tests:** menu fixture fails, valid passes; dict/param validation + cache invalidation.

### Task 13: Task scheduling and recovery are complete

**Files:** `task/src/lib.rs`, `task/src/pg_schedules.rs`, `web/src/pages/jobs.tsx`, `tests/schedule_timezone.rs`, `tests/job_recovery.rs`.
**Acceptance:** queue observability (pending/running/retrying/failed); run history/detail with attempts/error; retry/dead-letter; cron + IANA timezone; next-run preview; run-now; pause/resume; scheduler enqueue failure visible; worker resolves actor identities (no dead-letter of Admin jobs); retention job; audit. **Tests:** backlog counts, invalid cron/TZ, retry once, actor job runs, scheduler failure surfaces.

### Task 14: Storage limits and failure states

**Files:** `storage/src/routes.rs`, `storage/src/store.rs`, `web/src/pages/files.tsx`, `tests/upload_failures.rs`, `tests/quota.rs`.
**Acceptance:** pagination/filter; quota per tenant/owner; expired intent, duplicate complete, size/hash mismatch, missing object produce stable errors; deleting a row with a missing object still removes metadata; upload/delete audited; orphan/expired-intent reaper; S3 direct upload (`upload-url` → `complete`) has a page entry or the endpoints are removed. **Tests:** each failure path + cleanup + audit + direct-upload UI flow.

### Checkpoint: after Tasks 9–14

- [ ] System/task/storage matrix Complete.
- [ ] Focused crate tests pass.
- [ ] Audit export and job recovery demonstrated in e2e.
- [ ] Human review before Phase 2.

---

## Phase 2 — Messaging, Integrations, Member Closure

### Task 15: Campaign state machine, preview, scope, idempotency

**Files:** `messaging/src/routes.rs`, `messaging/src/publisher.rs`, `messaging/src/campaign.rs`, `web/src/admin/modules/messaging/campaigns.tsx`, `tests/campaign_flow.rs`.
**Acceptance:** draft → preview (count + sample) → send → per-delivery status → failed/retry/cancel; client idempotency key accepted and bound to payload; duplicate send returns the same campaign; `scope.dept/all` enforced in audience resolution; large audiences chunked/async, never a 30s serial loop. **Tests:** double send, scope denial, preview count, chunked fan-out, cancel.

### Task 16: Inbox and delivery operations

**Files:** `messaging/src/routes.rs`, `web/src/admin/modules/messaging/inbox.tsx`, `tests/inbox_ops.rs`.
**Acceptance:** read/unread/all-read/assign; delivery list per campaign with user/channel/status/error/attempts and CSV export; no dead `messaging.deliveries` menu. **Tests:** permission and state transitions.

### Task 17: Recipient resolution and real channel drivers

**Files:** `messaging/src/publisher.rs`, `messaging/src/jobs.rs`, `apps/forge-admin/server/src/wiring/providers.rs`, `web campaigns`, `tests/channel_delivery.rs`.
**Acceptance:** user → email/phone resolution (profile/contact source) before delivery; SMTP real send; SMS either a working driver or the channel is hidden/disabled with an explicit message; delivery failure recorded, never `sent`. **Tests:** address resolution, missing address, SMS disabled path, SMTP failure.

### Task 18: Consent and suppression

**Files:** `messaging/src/campaign.rs`, new migration, `web campaigns`, `tests/consent.rs`.
**Acceptance:** opt-out per channel/address; send excludes suppressed recipients; operator can view/add/remove suppression; audit. **Tests:** suppressed skipped; audit recorded.

### Checkpoint: after Tasks 15–18

- [ ] Campaign double-send, scope, recipient-resolution, and suppression tests pass.
- [ ] No channel can report `sent` without an address and a real driver.
- [ ] Human review before payment/member work.

### Task 19: Payment settlement is closed and atomic

**Files:** `integrations/src/webhooks.rs`, `integrations/src/payment_verify.rs`, `integrations/src/payment_events.rs`, `orders/src/payment_job.rs`, `apps/forge-admin/server/src/wiring/*`, new admin event route/page, `tests/payment_settlement.rs`.
**Acceptance (Q7; builds on Task 4):** WeChat v3 `resource` decrypted and `out_trade_no`/amount verified; Alipay `trade_status` (success only) and amount checked; claim + enqueue atomic; enqueue failure visible and re-drivable; payment events have an admin list/detail; forged/closed/refunded notifications never mark paid; when not dry-run, missing platform keys return **503** (refuse), never mark paid. **Tests:** valid paid, invalid ciphertext, closed Alipay, missing key 503, enqueue failure, duplicate replay, mismatched amount.

### Task 20: Integration writes, rotation, and apply atomicity

**Files:** `integrations/src/routes.rs`, `integrations/src/vault.rs`, `integrations_runtime.rs`, `web integrations`, `tests/integration_permissions.rs`.
**Acceptance:** list may use umbrella; save/test/disable require `integrations.<kind>.access` (umbrella no longer substitutes); test takes an explicit target; apply failure rolls back or is visible in status/audit; secret rotation records last success; boot apply failures surface in health/log. **Tests:** umbrella-only write 403, kind write 200, apply failure state, test target.

### Task 21: Member admin lifecycle

**Files:** `member/src/auth.rs`, `web/src/pages/members.tsx`, `tests/member_admin.rs`.
**Acceptance:** list + detail + enable/disable + session revoke + last login; audit each mutation; disabled member blocked on SMS/WeChat/OAuth. **Tests:** disable blocks all login paths; revoke invalidates session.

### Task 22: C-end sessions, profile, and limits

**Files:** `member/src/auth.rs`, `member/src/store.rs`, `tests/member_limits.rs`.
**Acceptance:** logout/revoke, profile edit, per-mobile/IP send+verify limits, OTP single-use, persistent code store (restart/multi-replica), no code echo. **Tests:** reuse rejected, limit blocked, logout invalidates, profile update.

### Checkpoint: after Tasks 15–22

- [ ] Messaging/integrations/member matrix Complete.
- [ ] Double-send, suppressed recipient, payment replay, and disabled-member tests pass.
- [ ] No fake-success delivery path remains.
- [ ] Human review before Phase 3.

---

## Phase 3 — Reference Modules, Product Ecosystem, and AI Closure

### Task 23: Orders lifecycle state machine

**Files:** `orders/src/lib.rs`, new `orders/src/lifecycle.rs`, migration for status history, `web` order detail/actions, regenerated `admin-schema.json`/`generated.ts`/`registry.tsx`, `tests/order_lifecycle.rs`.
**Acceptance (Q2: reference):** `draft → paid → cancelled` only; `mark paid` and `cancel` actions permissioned/audited; no refund/items/inventory; illegal transitions 409; status and audit visible in detail; `paid` only from a verified payment event or the authorized action. **Tests:** both actions + denial + illegal transition + payment event.

### Task 24: Orders tenant and validation

**Files:** `orders/src/lib.rs`, `tests/order_tenant.rs`.
**Acceptance (Q1: optional tenant):** `tenant_id` written from the principal only when the resource is tenant-scoped (mode required); otherwise nullable; qty/amount bounds; import rejects invalid rows with row numbers. **Tests:** tenant-scoped isolation; unscoped mode leaves no invented tenant; invalid import.

### Task 25: CRM reference correctness and relations

**Files:** `crm/src/lib.rs`, `web/src/pages/crm.tsx`, `web/src/admin/resources/overrides.ts`, `tests/crm_relations.rs`.
**Acceptance (Q2: reference):** opportunity form uses `title` (not `name`); stage enum matches the server exactly; customer → contacts/opportunities/activities visible in the detail drawer; owner is a user picker or clearly free text; no auto-timeline/stage automation. **Tests:** create/edit opportunity through the UI contract, enum mismatch rejected, relation filters.

### Task 26: CRM reference data quality

**Files:** `crm/src/lib.rs`, `tests/crm_quality.rs`, `apps/forge-admin/server/tests/crm_http.rs`.
**Acceptance (Q2: reference):** export → import round-trip succeeds for all CRM resources; import reports failed rows; scoped reads respect dept; no duplicate merge/tenant columns. **Tests:** round-trip, failed-row report, dept scope, HTTP create/edit.

### Task 27: Durable runs have an operator UI

**Files:** `apps/forge-admin/server/src/http/runs.rs`, `apps/forge-admin/server/src/wiring/http.rs` (GET routes), `web/src/pages/runs.tsx`, registry/menu, `tests/run_review.rs`.
**Acceptance:** GET list/detail/steps/artifacts; async start (no 30s inline execution); approve/reject from UI; restart recovery; `runs.create` for start and `runs.review` for decisions; `*` honored; no self-approval; retention job scheduled. **Tests:** list/detail, approve/reject, self-approval 403, restart recovery, retention invocation.

### Task 27A: Assistant loop is closed and least-privilege

**Files:** `apps/forge-admin/server/src/http/assistant.rs`, `apps/forge-admin/server/src/wiring/assistant_contrib.rs`, `crates/runtime/forge-assistant/src/engine.rs`, `web/src/admin/modules/assistant/AssistantPage.tsx`, `web/src/admin/http/admin-api.ts`, `tests/assistant_ui_contract.rs`.
**Acceptance:** `assistant.chat` enforced server-side; empty `tools` means **no tools** (explicit allowlist); `sources` config honored; confirmation request/response carries `pending_tool` and the UI round-trips it successfully; tool-call audit persisted and readable; conversation isolation. **Tests:** UI contract (token + pending_tool), 403 without permission, empty allowlist denies tools, audit row persisted.

### Task 28: KB and MCP are operable

**Files:** `forge-assistant` KB, `apps/.../http/kb*.rs`, `forge-mcp`, `web`, `tests/kb_ops.rs`, `tests/mcp_audit.rs`.
**Acceptance:** index rebuild/status honoring `[assistant.knowledge].index`, audience search with citations; MCP tool list + recent calls + audit; allowlist. **Tests:** audience filtering, citation, configured-path load, audit row.

### Task 29A: distribution becomes a product module

**Files:** `distribution/src/lib.rs`, `distribution/src/service.rs`, `distribution/src/pg.rs`, new `distribution/src/routes.rs`, `web` page, `tests/distribution_product.rs`.
**Acceptance (Q3):** `ResourceProvider` + router + real page for plans/accruals; persisted in `distribution_accrual`; permissions/audit; memory-only path removed or labelled demo; no placeholder page. **Tests:** plan CRUD, accrual list, authz denial, persistence, menu/registry.

### Task 29B: mall becomes a product module

**Files:** `mall/src/lib.rs`, `mall/src/service.rs`, provider, `web/src/admin/modules/mall/OrderList.tsx`, `tests/mall_product.rs`.
**Acceptance (Q3):** one write path — CRUD and `mall.order.create` both persist `mall_order`; soft delete/version; list/detail/cancel actions; permissions/audit; no placeholder. **Tests:** capability-created order appears in Admin list; CRUD; authz.

### Task 29C: affiliate becomes a product module

**Files:** `affiliate/src/lib.rs`, new resource/provider/page (or explicit merge into distribution), `tests/affiliate_product.rs`.
**Acceptance (Q3):** commission/rule/settlement surface with list/detail, permissions/audit, persistence; no hook-only module; docs updated. **Tests:** accrual from distribution hook, list/detail, authz.

### Task 29D: case-analysis stays an optional tracer

**Files:** `case-analysis` UI/menu or docs, `tests/case_profile.rs`.
**Acceptance:** case-analysis remains default-off; if kept, it has a run entry; otherwise removed from product docs; no dead menu. **Tests:** enable → menu/run entry; disable → no menu/registry.

### Checkpoint: after Tasks 23–29D

- [ ] Orders/CRM Reference-Complete tests pass.
- [ ] distribution/mall/affiliate product loops pass (menu → page → persistence → authz → audit).
- [ ] Runs/KB/MCP operator paths exercised.
- [ ] case-analysis is explicitly optional or removed from product docs.
- [ ] Human review before Phase 4.

---

## Phase 4 — Frontend Coverage and Day-2 Operability

### Task 30: Runtime schema/meta drift detection

**Files:** `web/src/admin/resources/runtime.ts`, `shell/manifest.ts`, `http/client.ts`, `tests/schema_drift.test.ts`.
**Acceptance:** boot fetches `/admin/meta` checksum; mismatch shows a banner and blocks destructive actions; tests cover match/mismatch.

### Task 31: Frontend states, i18n, a11y in CI

**Files:** `web/tests/**`, `scripts/ci.sh`, eslint config.
**Acceptance:** every page has empty/loading/error/retry; non-CRUD pages gate upload/delete/send/kick/test/config actions by the same permissions the backend enforces; i18n parity; icon labels; tests run in CI. **Tests:** per-page matrix, permission-gated action matrix, a11y.

### Task 32: Browser e2e golden path

**Files:** `scripts/e2e-admin.*`, `web/scripts/ui-check.mjs`, Playwright config.
**Acceptance:** login → dashboard → CRUD → upload → job retry → campaign send → audit on Linux with a disposable DB. **Tests:** CI job.

### Task 33: Backup, restore, and upgrade rehearsal

**Files:** `scripts/backup-restore.ps1/.sh`, `docs/ops/BACKUP.md`, `docs/UPGRADING.md`, `scripts/ci.sh`.
**Acceptance:** dump/restore into scratch DB, run migrations, boot `/ready`; upgrade from 0.1 schema passes checksum; restore leaves no orphan uploads. **Tests:** release/nightly job.

### Task 34: Runbooks and observability

**Files:** `docs/ops/RUNBOOKS.md`, metrics counters, dashboards doc.
**Acceptance:** runbooks for job, campaign, file, integration, AI, payment, tenant; counters for login/delivery/job/webhook failures; alert thresholds documented; health reflects DB/queue/object-store readiness and the worker profile exposes a probe.

### Task 35: Menu/page/API coverage gate

**Files:** `scripts/check-admin-frontends.mjs`, OpenAPI catalog / export, `web` tests.
**Acceptance:** menu `component_key` → registry page; schema resource → component map
(incl. affiliate); feature-gated keys allowed absent when resource not in schema;
orphan registry keys and orphan `src/pages` fail; runs in CI via
`check-admin-frontends`. **Required for Final Checkpoint (P5 / spec C12):** assert
page → OpenAPI path coverage for enabled menus (no “backend-only” operator
surface without a linked operation, and no dead page with zero documented routes).

### Checkpoint: after Tasks 30–35

- [ ] e2e green against disposable Postgres (`GOLDEN=1` / `e2e-admin`).
- [ ] Backup/restore and upgrade rehearsal green (`REQUIRE_BACKUP=1`).
- [x] Coverage gate includes menu/page **and** page→OpenAPI matrix (`scripts/check-admin-frontends.mjs` + KB/MCP/runs/payment-events OpenAPI ops).
- [x] Schema-drift banner + match/mismatch tests.
- [ ] Human review before release.

---

## Phase 5 — Release Evidence

### Task 36: Full release gate

- [ ] `bash scripts/ci.sh` green on Ubuntu and Windows primary host. *(deferred)*
- [ ] `cargo test --workspace --all-features`; PG 15/16 jobs; Node 20/22; pnpm 11.22. *(deferred)*
- [ ] Security audit with advisory DB available; no unreviewed ignores. *(deferred)*
- [x] Docs claims path prepared: CHANGELOG Unreleased, UPGRADING readiness/probe, RELEASE checklist docs items, RUNBOOKS/DASHBOARDS on live-doc allowlist.
- [ ] Tag `v0.2.0` only at this checkpoint (after Preflight + Contract green; do not bump versions early).

### Final Checkpoint

- [ ] All product modules Complete; orders/crm Reference-Complete; case-analysis explicitly optional. *(implementation claimed in WIP — evidence pending CI)*
- [ ] P0/P1 review findings closed with tests. *(implementation claimed — suite names remapped below)*
- [ ] `scripts/ci.sh` reproducible from a clean clone. *(deferred)*
- [ ] Migration + schema checksums stable across Windows/Linux. *(deferred)*
- [ ] Human sign-off.

---

## Residual backlog (post-review 2026-12-06)

### Closed in remediation pass

1. **Honesty** — Status rewritten; Phase 4/Final overclaims reverted; Task 35 acceptance narrowed.
2. **Q6** — MSRV raised to **1.88** (Decision restored; SUPPORTED + CI + Cargo.toml).
3. **Phase 0 evidence** — added/mapped:

| Plan name | Evidence now |
|-----------|----------------|
| `auth_defaults` | `forge-module-member/tests/auth_defaults.rs` |
| `role_guard` / `user_guard` | `authz_guard.rs` units + `security_surface` / `user_lifecycle` |
| `tenant_preflight` | `forge-admin-server/tests/tenant_preflight.rs` + `wiring::admin` units; **`FORGE_TENANT_UNSCOPED_ALLOW` implemented** (builtins + env) |
| `webhook_verify` | `payment_settlement.rs` (canonical name) |
| `ai_provider_ssrf` | `http/egress.rs` + `tests/ai_provider_ssrf.rs`; validate on provider write + probe |

### Closed in gate remediation (post-review follow-up)

4. **Commit train** — done (10 topical commits on `master`); additional remediation still uncommitted in working tree.
5. **P0 review blockers** — clippy workspace `-D warnings`, fmt Unix newlines, realtime_auth DI + hello contract, frontend typecheck/vitest, Q6 MSRV **1.88**, CI strip-matrix + `REQUIRE_PG` fail-closed + in-process pwsh standards, dict `type_code`, mall PG-only product write, WebAuthn Beta/not-MFA copy.
6. **Task 35 page→OpenAPI matrix** — implemented in `check-admin-frontends.mjs` (`PAGE_OPENAPI_PREFIXES`); OpenAPI catalog documents KB/MCP/runs/payment-events operator surfaces; `openapi_catalog` unit tests green.

### Still open

7. **Release gates** — full `scripts/ci.sh`, `REQUIRE_BACKUP=1`, `GOLDEN=1` e2e, `security-audit` (advisory DB), then version bump + `v0.2.0`.
8. **Human review / Final Checkpoint** — after Preflight green on a clean commit.
9. **Commit the remediation train** — topical commits for gate fixes (not tagged complete until CI evidence).
