# Comprehensive Review Remediation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the accepted review gaps while preserving the Module / Bundle /
Profile architecture and existing fail-closed security behavior.

**Architecture:** Make generated contracts line-ending invariant, remove the
remaining public Extension worldview, move aggregate queries to the system
Module, expose typed filters through the Admin shell, and promote the non-Admin
smoke Modules into the canonical Module tree. Admin visual changes stay within
the incumbent Ant Design Pro shell.

**Tech Stack:** Rust 1.85+, Tokio, Axum adapter, Postgres/sqlx, serde_json,
React 18, TypeScript, Ant Design Pro, Vitest, Playwright, PowerShell CI twins.

**Spec:** `docs/superpowers/specs/2026-12-04-comprehensive-review-remediation.md`

**Status:** Implementation complete and verified on 2026-12-04. Freeze this
track after commit/merge and do not mix further product polish into Foundation
Plan 1. The host policy blocked recursive deletion of ignored legacy build
directories, so the structural gates were hardened to validate Git-tracked
content instead of local ignored artifacts.

## Global Constraints

- Public vocabulary is Module / Bundle / Profile / Seam / Contribution.
- First-class Modules live in `crates/modules/forge-module-*`.
- Profile hosts are thin and contain no second descriptor map.
- Generated Admin schema hashes must be identical for LF and CRLF.
- Dashboard analytics must be aggregate-backed, not sampled detail pages.
- Existing authorization, audit, and transaction semantics remain intact.
- Every behavior change starts with a failing test.

## Review Focus

- A CRLF checkout must not change generated-contract identity.
- A profile must fail or compose using the same Module descriptors as the
  catalog, never a hand-written app-local substitute.
- A filter value must use the declared field and operator and must not bypass
  backend field authorization.
- A saved view must restore columns and filters together.
- A dashboard with more than 200 users or login rows must still report exact
  distributions and daily totals.

---

### Task 1: Make Generated Contracts Cross-Platform

**Files:**
- Create: `.gitattributes`
- Modify: `apps/forge-admin/web/tests/spec/schema.test.ts`
- Modify: `apps/forge-admin/web/scripts/generate-admin-spec.mjs`
- Modify: `scripts/check-admin-frontends.mjs`

**Interfaces:**
- Produces: `canonicalArtifactBytes(bytes: Buffer): Buffer` semantics in the
  generator and test: UTF-8 text with CRLF normalized to LF.
- Produces: `.gitattributes` rules forcing LF for the generated schema pair.

- [ ] **Step 1: Add a failing line-ending invariance test**

Add a Vitest case that hashes CRLF and LF variants of the committed schema and
expects both to equal `ADMIN_SCHEMA_SHA256`.

- [ ] **Step 2: Run the focused test and confirm failure**

Run: `pnpm --filter forge-admin-web exec vitest run tests/spec/schema.test.ts`
Expected: the CRLF variant fails under the current raw-byte hash.

- [ ] **Step 3: Normalize bytes before hashing**

Normalize `\r\n` to `\n` in the generator and test before SHA-256. Add
`.gitattributes` with `text eol=lf` for `admin-schema.json` and `generated.ts`.

- [ ] **Step 4: Validate the artifact in the structural gate**

`check-admin-frontends.mjs` computes the normalized SHA-256 and fails when it
does not equal `ADMIN_SCHEMA_SHA256`.

- [ ] **Step 5: Verify**

Run: `pnpm --filter forge-admin-web exec vitest run tests/spec/schema.test.ts`
Expected: PASS on Windows and Linux semantics.

### Task 2: Remove the Public Extension Worldview

**Files:**
- Delete: `proto/forge/extension/v1/extension.proto`
- Modify: `apps/forge-admin/web/src/pages/login.tsx`
- Modify: `apps/forge-admin/web/src/pages/dashboard.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Modify: module Rust doc comments and descriptions
- Modify: `docs/security/THREAT-MODEL.md`
- Modify: `scripts/check-standards.ps1`
- Modify: `scripts/check-standards.sh`

**Interfaces:**
- UI copy presents Module / Bundle / Profile composition.
- Standards reject a tracked `proto/forge/extension` tree.

- [ ] **Step 1: Extend the standards fixture expectation**

Add the tracked proto path and user-facing copy checks to the standards gate.

- [ ] **Step 2: Run standards and confirm failure**

Run: `powershell -File scripts/check-standards.ps1`
Expected: violations for the public Extension protocol/copy.

- [ ] **Step 3: Remove the protocol and replace terminology**

Delete the proto file, update user copy to Module terminology, and correct
current module comments/descriptions. Preserve historical migration identifiers
that are checksum-frozen.

- [ ] **Step 4: Verify**

Run: `powershell -File scripts/check-standards.ps1`
Expected: PASS in a clean workspace.

### Task 3: Correct Dashboard Aggregation

**Files:**
- Modify: `crates/modules/forge-module-system/src/catalog.rs`
- Modify: `crates/modules/forge-module-system/src/pg_catalog.rs`
- Modify: `crates/modules/forge-module-system/tests/catalog_paging.rs`
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/types.ts`
- Modify: `apps/forge-admin/web/src/pages/dashboard.tsx`

**Interfaces:**
- `CatalogStore::dashboard_stats(user_count, session_count)` returns:

```json
{
  "users": 0,
  "roles": 0,
  "menus": 0,
  "sessions": 0,
  "login_today": 0,
  "login_logs": 0,
  "login_trend": [{"day_unix": 0, "success": 0, "failed": 0}],
  "role_distribution": [{"id": "role", "name": "Role", "value": 0}],
  "recent_logins": []
}
```

- Dashboard consumes only this aggregate plus monitor/ready; it does not request
  detail pages for roles or users.

- [ ] **Step 1: Write the failing aggregate test**

Create more than 200 user extras and login rows, then assert exact role counts,
7-day trend totals, and 8 recent logins.

- [ ] **Step 2: Run and confirm failure**

Run: `cargo test -p forge-module-system --test catalog_paging dashboard_aggregates`
Expected: FAIL because trend/distribution/recent fields are absent.

- [ ] **Step 3: Implement Memory and Postgres aggregates**

Memory derives the same shape from catalog state. Postgres uses SQL aggregate
queries for daily login counts, role counts, and recent rows.

- [ ] **Step 4: Remove detail sampling from the frontend**

Use the aggregate payload for both charts and recent logins.

- [ ] **Step 5: Verify**

Run the focused Rust test and `pnpm --filter forge-admin-web test`.
Expected: PASS.

### Task 4: Add Typed List Filters and Filter-Aware Saved Views

**Files:**
- Modify: `apps/forge-admin/web/src/admin/shell/resources.ts`
- Modify: `apps/forge-admin/web/src/pages/crud-page.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/list-views.ts`
- Modify: `apps/forge-admin/web/src/list-views.ts`
- Modify: `apps/forge-admin/web/src/list-views-bar.tsx`
- Modify: `apps/forge-admin/web/tests/admin/saved-views.test.ts`

**Interfaces:**
- `ColumnDef.filterable?: boolean` defaults to true for visible editable value
  fields unless explicitly disabled.
- `SavedListView` includes `filters: Record<string, string | number | boolean>`.
- `applySavedView` restores columns/filters and `ListViewBar` applies filters to
  the ProTable form.
- CRUD requests emit nested `filters[n][field|operator|value]` keys through
  `buildListQuery`.

- [ ] **Step 1: Add failing saved-view filter tests**

Assert that a named view round-trips filters and that unknown filter fields are
not persisted.

- [ ] **Step 2: Run and confirm failure**

Run: `pnpm --filter forge-admin-web exec vitest run tests/admin/saved-views.test.ts`
Expected: FAIL because saved views only contain visible columns.

- [ ] **Step 3: Implement filter schema and request mapping**

Expose declarative search columns for text, enum/select, boolean and numeric
fields. Parse ProTable params into typed `CrudFilter[]` and use
`buildListQueryString`.

- [ ] **Step 4: Persist and restore filters**

Extend list-view state, storage validation, save/apply/reset, and the form
integration.

- [ ] **Step 5: Verify**

Run focused Vitest and `pnpm --filter forge-admin-web typecheck`.
Expected: PASS.

### Task 5: Promote Non-Admin Smoke Modules

**Files:**
- Create: `crates/modules/forge-module-health/Cargo.toml`
- Create: `crates/modules/forge-module-health/src/lib.rs`
- Create: `crates/modules/forge-module-worker/Cargo.toml`
- Create: `crates/modules/forge-module-worker/src/lib.rs`
- Modify: `Cargo.toml`
- Modify: `apps/api-minimal/Cargo.toml`
- Modify: `apps/api-minimal/src/main.rs`
- Modify: `apps/worker/Cargo.toml`
- Modify: `apps/worker/src/main.rs`
- Modify: `scripts/check-dep-edges.ps1`
- Modify: `scripts/smoke-examples.ps1`

**Interfaces:**
- `forge_module_health::{MODULE_ID, HealthModule, describe}`.
- `forge_module_worker::{MODULE_ID, WorkerModule, describe}`.
- Apps contain composition only; no local Module implementation or descriptor
  match.

- [ ] **Step 1: Add failing Module contract tests**

Assert ids, provided seams, and mergeable Router/Job contributions from the new
crates.

- [ ] **Step 2: Run and confirm failure**

Run:

```text
cargo test -p forge-module-health -p forge-module-worker
```

Expected: FAIL because the packages do not exist.

- [ ] **Step 3: Implement the Module crates and thin hosts**

Move the existing smoke behavior into canonical Module crates and keep the two
apps as profile resolution/preflight/start hosts.

- [ ] **Step 4: Verify**

Run profile smoke:

```text
powershell -File scripts/smoke-examples.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

### Task 6: Repair Admin Entry Accessibility and Product Contract

**Files:**
- Create: `apps/forge-admin/web/PRODUCT.md`
- Create: `apps/forge-admin/web/DESIGN.md`
- Modify: `apps/forge-admin/web/src/styles.css`
- Modify: `apps/forge-admin/web/src/pages/login.tsx`
- Modify: `apps/forge-admin/web/src/theme-context.tsx`
- Modify: `apps/forge-admin/web/src/pages/dashboard.tsx`

**Interfaces:**
- `--fa-primary: #0958d9` is the default accessible action color.
- `--fa-muted` meets 4.5:1 for normal text in light and dark themes.
- Login copy names user outcomes instead of internal implementation.
- Focus-visible styling is explicit for buttons, links, inputs, and selects.

- [ ] **Step 1: Preserve the failing detector evidence**

Record current live detector findings: desktop and mobile contrast violations,
colored glow, and purple gradient.

- [ ] **Step 2: Update the visual tokens and copy**

Remove purple/glow decoration, darken the primary action color, strengthen muted
text contrast, add focus-visible rings, and replace plugin-oriented copy.

- [ ] **Step 3: Verify in the browser**

Run the Vite app, inspect 1440×900 and 390×844, and run Impeccable detection.
Expected: no low-contrast, colored-glow, or AI-palette findings.

- [ ] **Step 4: Document product and design truth**

Create concise `PRODUCT.md` and `DESIGN.md` from the actual shipped Admin
workflows and tokens.

### Task 7: Final Gates and Workspace Cleanup

**Files:**
- Delete only verified ignored legacy artifacts:
  `packages/`, four legacy `apps/forge-admin/web-*` directories, and obsolete
  `templates/*`.

**Interfaces:**
- None.

- [ ] **Step 1: Verify each target is untracked and inside the workspace**

Run `git ls-files` for each path and resolve absolute paths before deletion.

- [ ] **Step 2: Remove stale local artifacts**

Use native PowerShell `Remove-Item -LiteralPath` with validated exact paths.

- [ ] **Step 3: Run full verification**

```text
pnpm --filter forge-admin-web lint
pnpm --filter forge-admin-web typecheck
pnpm --filter forge-admin-web test
pnpm --filter forge-admin-web build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -j 2 -- -D warnings
cargo test --workspace --all-targets -j 2
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
powershell -File scripts/security-audit.ps1
```

- [ ] **Step 4: Review the final diff**

Confirm no unrelated user changes, no generated artifact drift, and no
remaining hard-rule violations.

