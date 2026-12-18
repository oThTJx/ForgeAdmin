---
audience: developer
status: active
title: Active programs
---

# Active programs

In-flight or recently completed design/plan pairs. Completed work from
2026-12-11 and earlier lives in
[`docs/archive/superpowers/`](../archive/superpowers/plans) and is never a
current authority. Live rules remain [`STANDARDS.md`](../STANDARDS.md) and
[`ADR/`](../ADR/README.md).

## 2026-12-16 — Module kind directory layout

| Spec | Plan |
|------|------|
| [Module kind 目录布局与命名约束](specs/2026-12-16-module-kind-directory-layout-design.md) | [Implementation](plans/2026-12-16-module-kind-directory-layout.md) |

## 2026-12-18 — TenantProduct instance scoping

| Program | Spec | Plan |
|---------|------|------|
| Control plane + dual-scope RBAC | [design](specs/2026-12-17-control-plane-tenant-rbac-design.md) | [plan](plans/2026-12-17-control-plane-tenant-rbac.md) |
| TenantProduct scoping + layered config | [design](specs/2026-12-18-tenant-product-scoping-design.md) | [plan](plans/2026-12-18-tenant-product-scoping.md) |
| W6 control-plane hardening | same 12-17 design §13 | [plan](plans/2026-12-18-w6-control-plane-hardening.md) |
| W7 permission catalog / entitlement / billing / lifecycle / SSO | same 12-17 design §13 | [plan](plans/2026-12-18-w7-entitlements-billing-identity.md) |
| W8 ops / secrets / data authz / release | same 12-17 design §13 | [plan](plans/2026-12-18-w8-ops-data-authz-release.md) |

## 2026-12-15 — Application shell, distribution, migrations

| Program | Spec | Plan |
|---------|------|------|
| Admin route scope + ShellPack | [design](specs/2026-12-15-shared-admin-surface-design.md) | [plan](plans/2026-12-15-admin-route-scope-and-shell-packs.md) |
| Tenant Product entitlement | same design | [plan](plans/2026-12-15-tenant-product-entitlement.md) |
| Platform-admin console nav | [design](specs/2026-12-15-platform-admin-console-nav-design.md) | [plan](plans/2026-12-15-platform-admin-console-nav.md) |
| App menu flat nav | [design](specs/2026-12-15-app-menu-flat-nav-design.md) | [plan](plans/2026-12-15-app-menu-flat-nav.md) |
| Distribution overhaul | [design](specs/2026-12-15-distribution-overhaul-design.md) · [line accrual](specs/2026-12-15-distribution-catalog-line-accrual-design.md) | [W1 plan](plans/2026-12-15-distribution-overhaul-w1.md) |
| Versioned migrations | [design](specs/2026-12-15-versioned-migrations-design.md) | [W1 plan](plans/2026-12-15-versioned-migrations-w1.md) |

## 2026-12-14 — Module kind and multi-tenancy (implemented reference)

The authoritative decisions are
[ADR-030](../ADR/030-module-kind-and-app-scope.md) and
[ADR-031](../ADR/031-foundational-multi-tenancy.md); ops guidance is
[`ops/MULTI-TENANCY.md`](../ops/MULTI-TENANCY.md). Plan prose and checkboxes are
implementation history, not a re-run queue.

| Track | Spec | Plans |
|-------|------|-------|
| Module kind | [design](specs/2026-12-14-module-kind-app-scope-design.md) | [W1a](plans/2026-12-14-module-kind-w1a.md) · [W1b](plans/2026-12-14-module-kind-w1b-deletions.md) · [W1c](plans/2026-12-14-app-menu-roots-w1c.md) · [W2](plans/2026-12-14-mall-distribution-w2.md) · [W3](plans/2026-12-14-app-access-scope-w3.md) · [W4](plans/2026-12-14-app-catalog-w4.md) |
| Multi-tenancy | [design](specs/2026-12-14-multi-tenancy-foundation-design.md) | [MT1](plans/2026-12-14-multi-tenancy-mt1-identity-membership.md) · [MT2](plans/2026-12-14-multi-tenancy-mt2-rbac-settings.md) · [MT3](plans/2026-12-14-multi-tenancy-mt3-data-plane.md) · [MT4](plans/2026-12-14-multi-tenancy-mt4-gates-seeds-frontend.md) |

## 2026-12-13 — AI parameter defaults

| Spec | Plan |
|------|------|
| [AI 参数：部署默认 + 用途覆盖](specs/2026-12-13-ai-param-defaults-overrides-design.md) | [Implementation](plans/2026-12-13-ai-param-defaults-overrides.md) |

## Conventions

- A plan describes execution; a spec describes design. Neither overrides an
  Accepted ADR or STANDARDS.
- When a program completes, move its spec/plan to
  `docs/archive/superpowers/` and leave only a decision record here.
- Do not link live docs or CI to archive content.
