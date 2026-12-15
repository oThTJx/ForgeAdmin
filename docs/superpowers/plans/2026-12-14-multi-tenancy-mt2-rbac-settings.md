# Tenant-Scoped RBAC And Settings (MT2) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver WorkOS-style hybrid RBAC (platform templates + tenant-owned
cloned roles) and a first-class settings surface with explicit `scope` (no
empty-string global sentinel). Supersede ADR-028 D5.

**Architecture:** `forge_role_templates` are platform blueprints.
`forge_roles` always carry a real `tenant_id`; tenant create clones templates.
Memberships reference tenant role ids only. `forge-module-settings` owns
`forge_settings(scope, tenant_id, key, …)` with CHECK constraints,
`SettingsKeyContribution`, write ACL, DB revision, and audit.

**Tech Stack:** `forge-module-system`, `forge-module-settings`, `forge-auth`,
`forge-admin-runtime`, baseline schema.

**Spec:** `docs/superpowers/specs/2026-12-14-multi-tenancy-foundation-design.md`
**Decision:** `docs/ADR/031-foundational-multi-tenancy.md`

## Global Constraints

- No `tenant_id = ''` sentinel. Templates have no tenant column; deployment
  settings/grants use `scope` + `tenant_id IS NULL`.
- No live cross-tenant template binding on memberships; clone on tenant create.
- No dual settings surface; delete `forge_params` in this cutover.
- Baseline cutover only; no ALTER migrations.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Role templates and tenant roles

- [ ] Baseline `forge_role_templates` (id, name, `menu_ids`, `data_scope`,
      `dept_ids`, builtin, ...) — platform-only table, **no** `tenant_id`, **no**
      `permissions` column (ADR-028 D1/D2: codes derive from `menu_ids`).
- [ ] Baseline `forge_roles` with `tenant_id text not null` (real ids only),
      same authorization columns as templates, optional `source_template_id`,
      unique `(tenant_id, name)`. Still no `permissions` column on the role row.
- [ ] Tenant create transaction: clone default templates into `forge_roles` for
      that tenant; seed the tenant-admin membership against those role ids.
      Cloned system roles stay non-deletable by tenant admins
      (`source_template_id` / builtin provenance).
- [ ] Role CRUD: platform manages templates; tenant admins manage only their
      `forge_roles`; templates are not assignable to memberships.
- [ ] Delete guards: a role assigned to a membership cannot be deleted; builtin
      templates cannot be deleted.
- [ ] Tests: clone on create; membership rejects template ids; tenant A cannot
      see tenant B roles; editing a template does **not** change existing
      tenant role rows.

### Task 2 — Assignment and permission materialization

- [ ] `forge_user_tenants.role_ids` accepts only `forge_roles` ids of the same
      tenant.
- [ ] Materialize derived codes (`menu_ids` → permissions) and data-scope attrs
      into `forge_user_tenants` (membership cache only — not a role column);
      recompute on role/membership change. This replaces user-row
      `authz_sync` from ADR-028 D6 for tenant users.
- [ ] Session loads the bound membership snapshot;
      `is_platform_admin` is the only `*` path (flag, not a membership role /
      permission string).
- [ ] Role/membership changes bump `perm_version` and revoke affected sessions
      for that tenant only.
- [ ] Drop `forge_user_extras` and `forge_users.permissions` in the cutover.
- [ ] Tests: role change refresh, cross-tenant rejection, revoked session.

### Task 3 — Menu tree

- [ ] `/admin/menus/tree`: after app filtering (ADR-030), keep menus in the
      bound membership's role `menu_ids`; keep structural ancestors.
- [ ] Menu definitions stay global; writes remain platform-operator only.
- [ ] Do not add `tenant_id` to `forge_menus`.
- [ ] Tests: tenant A/B different menus; no leakage.

### Task 4 — Departments

- [ ] Enforce `forge_depts.tenant_id` on create/update; role `dept_ids` must
      reference departments in the same tenant.
- [ ] Listing and assignment filter by effective tenant.
- [ ] Tests: cross-tenant dept id rejected.

### Task 5 — Settings module (single surface)

- [ ] Create `crates/modules/forge-module-settings/` (Platform, base bundle,
      always linked, `module_kind = Platform`).
- [ ] Baseline `forge_settings` with `scope` (`deployment|tenant`), nullable
      `tenant_id`, CHECK as in the design, unique `(scope, tenant_id, key)`
      (nulls not distinct or partial uniques). Delete `forge_params` and the
      old params surface entirely.
- [ ] `SettingsKeyContribution` fixed slot on `ModuleContributions`: key
      `{owner}.{area}.{name}`, type, scope, default, group, `title_i18n`,
      optional description/validator. Reject duplicates. No private config
      tables.
- [ ] Write ACL: `settings.deployment.write` (platform) /
      `settings.tenant.write` (tenant admin). Reject scope/tenant mismatches.
- [ ] Admin `/admin/settings` UI grouped by contribution `group`.
- [ ] `SettingsService` resolves tenant override then deployment; DB-backed
      revision; multi-replica coherent reads; audit on write.
- [ ] Register `ui.multi_app.enabled` (deployment, group `ui`); W3 only reads.
- [ ] Wire `modules.toml`, base bundle, Cargo, registry, OpenAPI/Admin schema;
      document the Contribution in STANDARDS / MODULE-AUTHORING.
- [ ] Tests: typed default, unknown key, override, ACL, audit, revision,
      `/admin/params` 404.

### Task 6 — Documentation

- [ ] ADR-028 amendment (D5 superseded): template→clone roles; menus global;
      codes still derive from `menu_ids`; `is_platform_admin` is the only `*`
      path; D6 materialization moves to memberships.
- [ ] Update MULTI-TENANCY / PLATFORM-CONTRACTS / USER-GUIDE / CONFIGURATION.

### Task 7 — Acceptance

- [ ] `cargo test -p forge-module-system -p forge-module-settings -p forge-auth -p forge-admin-server`
- [ ] New tenant has cloned roles; memberships never hold template ids.
- [ ] Role/template tables have no `permissions` column; membership cache does.
- [ ] Template edit leaves existing tenant roles unchanged.
- [ ] Tenant A cannot edit tenant B roles/users/depts.
- [ ] Settings deployment write denied to tenant admin; audit present.
- [ ] Grep shows no `tenant_id = ''` / empty-string global convention in new
      schema or runtime authority paths.
- [ ] `powershell -File scripts/check-standards.ps1`

## Risks

- Splitting templates vs roles touches seeds and every role assignment path;
  do it once in the cutover, no dual-write period.
- Accidental live linking of templates recreates cross-tenant blast radius;
  keep the assignability check in the store, not only UI.
- In-process settings caches without DB revision checks diverge across
  replicas; treat DB revision as authority.
