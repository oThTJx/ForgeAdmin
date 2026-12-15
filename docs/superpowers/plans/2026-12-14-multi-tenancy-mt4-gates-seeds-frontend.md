# Multi-Tenancy Gates, Seeds, Frontend And Closeout (MT4) Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use

**Status:** **Landed** (checkboxes synced to tree 2026-12-15; ADR-031 §7 Tenant|Global only).
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [x]`) syntax for tracking.

**Goal:** Make tenant omissions fail the build/boot, seed a correct single- and
multi-tenant baseline, ship tenant selection/switching in the Admin UI, and
close the documentation/decision chain.

**Architecture:** Boot preflight checks every resource declaration; a static
gate scans schema baselines for tenant columns and unique keys against an
allowlist; envelope constructors require tenant. The frontend selects tenant
before application and keeps tenant in every query key.

**Tech Stack:** host preflight (`wiring/admin.rs`), `scripts/*`, seeders, Admin
web (login, layout, query keys), Playwright e2e.

**Spec:** `docs/superpowers/specs/2026-12-14-multi-tenancy-foundation-design.md`
**Decision:** `docs/ADR/031-foundational-multi-tenancy.md`

## Global Constraints

- A new tenant-owned table without `tenant_id` fails the gate; global tables
  must be added to the allowlist with a reason.
- Business code cannot construct a global envelope/job; the guard is testable.
- No compatibility path for the old tenant mode, `attrs.tenant` or the tenant
  header.
- RLS ships in MT3; MT4 verifies gates and e2e, and refuses any claim of
  isolation that skips the RLS negative tests.
- No empty-string `tenant_id` global convention remains in schema or docs.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Boot and static gates

- [x] Extend `preflight_tenant_fields` (`apps/forge-admin/server/src/wiring/admin.rs`)
      to every `AdminResourceSpec`, not samples; allowlist explicit global
      resources.
- [x] Finalize the `check-tenant-schema` allowlist. The script landed in MT1 and
      the envelope extension in MT3; do not defer the first gate to this wave.
- [x] Confirm the envelope guard (MT3) runs in CI: business modules cannot
      construct global envelopes/jobs; jobs/envelopes without tenant do not
      compile.
- [x] Add the gates to `check-standards` and CI documentation.

### Task 2 — Seeds

- [x] Default tenant `default`; platform `forge_role_templates`; clone into
      tenant `forge_roles` on create; platform operator; one tenant-admin
      membership on cloned roles; demo second tenant (also cloned).
- [x] Replace `attrs.tenant` seeding with membership rows; remove the old
      attribute write path.
- [x] Menus remain global; per-tenant role assignments control visibility.
- [x] Tests: seed idempotency, single mode default tenant, multi mode two
      tenants, disabled tenant sample.

### Task 3 — Frontend

- [x] Login: tenant picker (0/1/many memberships) before the application picker;
      platform operators choose global or a tenant.
- [x] Replace `TenantSwitcher` header writes with `POST /admin/session/tenant`;
      on change, revalidate the app and refetch identity, menus and tenant-scoped
      queries.
- [x] Query keys include tenant (`adminQueryKeys.*` prefix or filter key); clear
      caches on tenant switch.
- [x] User management: membership editor (tenant, roles, dept, status); tenant
      admin sees only own tenant; platform operator selects context.
- [x] Remove `x-forge-admin-tenant` injection from `forge-client.ts`.
- [x] Use `identity.is_platform_admin` for platform-only controls; remove the
      `permissions.includes("*")` check.
- [x] Centralize the tenant UI policy: every resource table, form, filter,
      import/export, and the jobs/audit/notifications/settings pages read the
      shared policy. `single` hides tenant controls; `multi` shows them only to
      platform admins; tenant users see a fixed tenant with no control. No
      page-local `tenantMode` checks.
- [x] Clients never send a tenant override for normal writes; the server stamps
      the mode default or the session tenant and rejects a foreign tenant.
- [x] Header/profile shows a read-only tenant name for tenant users; platform
      admins see the switcher; `single` hides both.
- [x] Settings page honors scope: platform admins edit deployment defaults and
      tenant overrides; tenant admins edit their tenant values only and never
      see deployment rows.
- [x] Tests: `single` hides; `multi` platform shows; `multi` tenant user hides;
      form submit cannot change `tenant_id`; filters and exports omit it.

### Task 4 — End-to-end

- [x] Single mode: login goes straight in; every request/row uses `default`;
      tenant columns, fields, filters and switchers are absent.
- [x] Multi mode: tenant picker → app picker → app home; switching tenant may
      change the app set. Platform admin sees tenant controls; a tenant user
      does not.
- [x] Cross-tenant API access returns 404/403; tenant admin cannot see other
      tenants' users/roles/files/jobs.
- [x] Disabled tenant: login and existing sessions blocked.
- [x] Jobs/outbox/audit/storage: two-tenant scenario proves isolation.
- [x] Platform operator cross-tenant read leaves an audit row.
- [x] Tenant A API key cannot read tenant B; a deployment key cannot call a
      business API.
- [x] Two tenants' realtime sockets are isolated; tenant switch reconnects.
- [x] Any search surface returns only the bound tenant's rows.

### Task 5 — Documentation and claims

- [x] Rewrite `docs/ops/MULTI-TENANCY.md`: mandatory dimension, `single|multi`,
      membership, hybrid template-clone RBAC, settings/grants scope model,
      `Global` allowlist, session rotation, data-plane matrix, app+RLS
      isolation, gates, non-goals, engineering posture (no intentional debt).
- [x] Update `docs/CONFIGURATION.md`, `docs/USER-GUIDE.md`, `docs/FRONTENDS.md`,
      `docs/STANDARDS.md`, `docs/MODULE-AUTHORING.md`,
      `docs/PLATFORM-CONTRACTS.md`, `docs/security/THREAT-MODEL.md`.
- [x] Update `scripts/check-docs-claims.mjs`: remove the stale "not a SaaS
      tenant product" statement only after implementation; keep the ban on
      claiming completeness early.
- [x] `docs/UPGRADING.md` / `CHANGELOG.md`: breaking cutover (env values,
      memberships, tenant roles, sessions, storage keys, DB recreate).

### Task 6 — Closeout

- [x] ADR-031 → Accepted; ADR-028 amendment recorded; ADR-030 tenant sections
      point to ADR-031/spec.
- [x] `docs/superpowers/README.md`: MT1–MT4 statuses.
- [x] Final gates: `check-standards`, `check-tenant-schema`, `check-dep-edges`,
      `check-admin-frontends`, `check-docs-claims`.
- [x] Final grep audit: no `attrs.tenant` authority, no tenant header, no
      `"default"` fallback in `multi`, no tenant-less business envelope/job,
      no `tenant_id = ''` global sentinel, request role has no `BYPASSRLS`.

## Acceptance

- A new module/table cannot ship without a tenant decision: it either has a
  tenant column or is allowlisted, and the gate proves it.
- A tenant-bound request cannot read or write another tenant's data through any
  API, job, event, audit, notification, file or AI call.
- Single-tenant deployments run the same code path with `default`, not a
  stripped-down disabled path.
- `Global` cannot reach tenant-owned APIs; roles are cloned per tenant;
  settings/grants use scope+NULL; RLS negative tests pass; settings write ACL
  and audit are evidenced from MT1/MT2/MT3.
- ADR-028/030/031, spec, plans and docs agree; no intentional foundation debt.

## Risks

- `check-docs-claims` intentionally blocks premature "complete SaaS" claims; do
  not delete it to make the build green.
- Frontend tenant switching touches cache, menus and app binding; ship tenant
  picker and app picker as one flow to avoid half-bound sessions.
- Baseline recreation is destructive; require an explicit operator backup step
  in `UPGRADING.md`.
