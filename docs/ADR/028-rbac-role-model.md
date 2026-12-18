# ADR-028: RBAC role model — menu/button authority, role data scope, product roles

Status: Accepted (D5 superseded 2026-12-14 by
  [ADR-031](031-foundational-multi-tenancy.md))
Date: 2026-12-10
- Supersedes: the `RoleRecord.permissions` + `{resource}.scope.*` model
- Related: [ADR-002](../archive/research/architecture/ADR-002-authz-and-session.md)
  (authorization dimensions and session invalidation),
  [ADR-021](021-module-bundle-profile.md),
  [ADR-025](025-rust-native-runtime-boundaries.md)
- Historical design (non-normative): [`archive design`](../archive/superpowers/specs/2026-12-10-rbac-role-model-design.md)

**Amended 2026-12-17:** roles are product-scoped and the wildcard role is gone
([role productization design](../superpowers/specs/2026-12-16-role-productization-design.md),
ADR-030 / ADR-031 amendments). Each role carries `product_id` (server-owned) and
`system` (a derivation from the product, read-only through the console); menu
grants must stay inside the product's ceiling. `forge_roles.builtin` is removed,
the role-template shelf (`forge_role_templates` and its `builtin` column) is
deleted with its CRUD routes, the seeded `role-admin` role no
longer exists, and the only wildcard source is the `is_super_admin` account flag.
D3 below is therefore superseded; D1's `builtin` arm of the derivation formula
does not apply, and the seeded `admin` account stays protected as an account
(`builtin_user_protected`).

## Context

The previous model carried two parallel sources of truth: `RoleRecord.permissions`
(flat permission codes) and `menu_ids` (navigation nodes), edited with two
unrelated controls. A role could therefore be granted a code it could not reach
in the UI, and vice versa. Data range was expressed as per-resource permission
codes (`{resource}.scope.all`, `{resource}.scope.dept`) that every module had to
write and every operator had to discover. Builtin super administration had no
protection: the seeded admin role and user could be deleted or demoted, locking a
deployment out. API-key issue could delegate to another account without proving
the issuer covers it. Under the then-named `FORGE_TENANT_MODE=required`
(now `multi`, ADR-031), `/admin/users` and `/admin/depts` ignored the
caller's tenant.

## Decision

### D1 — Menu/button nodes are the only authorization source of truth

A role stores `menu_ids` (directory/page/button node ids) and nothing else about
authorization. Its effective codes are derived:

```
permissions(role) = { node.permission | node.id ∈ role.menu_ids,
                                       node.menu_type ≠ "dir",
                                       node.permission ≠ null }
```

(The original `builtin ? ["*"]` arm is superseded — see the 2026-12-17
amendment; `*` belongs to the `is_super_admin` account flag.)

`RoleRecord.permissions` and the `forge_roles.permissions` column do not exist.
Directory nodes carry no permission; a page or button node owns exactly one
code, and one code may be carried by several nodes (union on derivation).

### D2 — Data range is a role attribute, not a capability

`data_scope ∈ {all, dept_and_sub, dept, custom, self}` with the total order
`all > dept_and_sub > dept > custom > self`. `custom` carries `dept_ids`
(exact match, no descendants). `{resource}.scope.*` codes and
`AdminResourceSpec.scopes` declarations are removed from product modules;
the `ScopeSpec` contract field stays for Capability metadata only.

The effective scope of a user is materialized into identity attributes
`data_scope` / `data_scope_depts` (plus the pre-existing `dept_id` / `dept_scope`),
and `PermissionPolicy::record_scope` reads only those attributes. A resource that
does not declare the required column (`dept_id` for department scopes, `owner_id`
for `self`) yields `RecordScope::None` — fail closed, never "all".

### D3 — Builtin super administrator is protected and implied `*` (superseded 2026-12-17)

> **Historical.** The `builtin` role column and `role-admin` seed are deleted.
> The only wildcard is the `is_super_admin` account flag; the seeded `admin`
> account remains protected as `builtin_user_protected`. Last-super-admin and
> self-delete guards still apply to that flag (see ADR-031).

~~`builtin = true` marks the super administrator role (seeded `role-admin`; legacy
roles holding `*` at migration time). It is equivalent to `*`, is never derived
from `menu_ids`, and cannot be deleted, disabled, renamed, or re-granted
(`403 builtin_role_immutable`; the field is server-owned, so a client sending
`builtin` is refused). The seeded `admin` user is protected independently
(`403 builtin_user_protected`), and no mutation may reduce the number of active
super administrators to zero (`403 last_super_admin`). Self-deletion is refused
(`403 self_delete`).~~

### D4 — Permission patterns are `*` or a trailing segment wildcard

`permission_pattern_covers(pattern, required)` accepts `*`, an exact code, or a
trailing `p.*` where `prefix = p` and `required == p` or `required` starts with
`p.`. `system.*` therefore matches `system.user.access` but not `system` or
`sysuser.*`. Patterns are accepted in API-key scopes, issuer-coverage checks, and
operator grants; the published catalogue contains exact codes only, and role
derivation never produces a pattern (whole-domain grants are expressed by ticking
a subtree). The frontend `hasPermission` implements the same rule.

### D5 — Tenants isolate users and departments; roles and menus are global

**Superseded by [ADR-031](031-foundational-multi-tenancy.md) (2026-12-14):**
tenant-owned `forge_roles` per identity domain; the `forge_role_templates`
blueprint shelf and its clone-on-create step were later deleted outright
(ADR-031 amendment, 2026-12-17); memberships assign tenant role ids only; menu
definitions and permission codes stay global. Platform operator authority is the
identity domain (no tenant membership) plus permission codes / `is_super_admin`
— not a separate `is_platform_admin` flag (removed). D1–D4 (menu_ids as authz
source, data_scope attribute, permission patterns; D1's builtin-template arm is
void with the shelf) remain in force under the new tables. Historical wording
used `FORGE_TENANT_MODE=required` (now `multi`); the current tables and runtime
rules live in ADR-031.

### D6 — Permission changes are one atomic write per holder

Role create/update/delete, role enable/disable, user role/department changes, menu
permission-code changes, and department deletion all funnel through
`authz_sync`: read the account, rewrite `permissions`, `attrs.data_scope`,
`attrs.data_scope_depts`, bump `perm_version`, **one** `save`, then revoke that
user's sessions. An unchanged result writes nothing, so re-running the backfill is
idempotent and does not log anyone out.

### D7 — Schema baseline plus idempotent permission backfill

Schema ships as one `schema-baseline` per ledger owner (`forge.host` and each
`forge.module.*`). The role table carries `menu_ids`, `data_scope`, and
`dept_ids` directly; there is no legacy `permissions` column and no RBAC data
migration. On boot, an idempotent backfill re-materializes every user's
permissions and scope; an unchanged result writes nothing, so it does not log
anyone out.
## Consequences

- One authorization source removes the "granted but unreachable" class of bug; the
  role form and the navigation tree read the same nodes.
- Modules must declare a menu or button node for every published code; CI enforces
  it (`menu_coverage`, `rbac_menu_coverage`). Adding an action now means adding a
  `button_seed`.
- Operators pick a data range per role instead of hunting for scope codes, and a
  resource that forgets a column degrades to no rows instead of leaking all rows.
- Deleting a department rewrites every role's `dept_ids` and re-materializes the
  affected holders; a `custom` role emptied by that deletion denies everything
  (fail closed) instead of silently widening.
- Propagation is not transactional across the role table and the user table: a
  failure mid-way leaves the role updated and some holders stale. Every step is
  idempotent and the startup backfill converges, so retrying is safe. One case is
  not covered by that convergence: a **seed-time menu removal** strips the node id
  from every `role.menu_ids` but does not re-materialize holders, so a deleted
  button's code stays live on existing sessions until the next boot backfill
  (the seed report is the operator's signal to restart).
- Upgrading from a pre-baseline database requires a fresh database and data
  import; see [`UPGRADING.md`](../UPGRADING.md).
- Rollback is a database restore; binaries that expect legacy role columns
  cannot read the current schema.

## Alternatives considered

- **Keep both `permissions` and `menu_ids`** (dual write). Rejected: it preserves
  exactly the drift this change removes.
- **Per-resource scope override rows.** Rejected for now: the role enum plus the
  materialized attributes cover the operational cases without a second table.
- **Role inheritance / role groups and ABAC/CEL.** Out of scope; the enumeration
  and the fixed order answer "which rows" with one field.
- **Tenant-scoping roles and menus too.** Rejected for this iteration; later
  superseded by ADR-031: tenant roles are clones of platform templates; menu
  definitions stay global; live cross-tenant template binding is forbidden.

## Amendment 2026-12-17: three shells and ceiling-based RBAC

The control-plane / tenant RBAC design amends the role model:

- Three shells: `control` (deployment identity, no product), `tenant_base`
  (tenant identity, base surface only) and `product(P)` (tenant identity, one
  product). A control plane is never a product.
- `MenuRecord.surface` is `control` | `base` | `capability`; `expand` is used
  **only** for ceilings (and display ancestors), never to expand role grants
  into descendant buttons. `effective_menus = owner ? ceiling : raw_grants ∩
  ceiling`; `effective_permissions` is derived from that set.
- `forge_roles.product_id` and product-derived system roles (`sys:{product}` /
  `{tenant}:sys:{product}`) are removed. Tenant roles are tenant-scoped with no
  product binding; their ceiling is `expand(base) ∪ ⋃ expand(caps(assigned
  products))`. Deployment roles are deployment-scoped.
- Each tenant has a built-in Owner role (stable id `owner` or
  `owner:{tenant}`) whose effective menus are computed at runtime from the
  current shell ceiling; Owner rows are immutable and never materialized with
  a giant menu list. Last-Owner removal is refused.
- Role grants are stripped by relative difference when a tenant loses a
  product, a product's capability set shrinks, or a menu surface becomes
  `control`; shared capabilities stay while another assigned product still
  provides them. Holders are rematerialized and sessions invalidated.
