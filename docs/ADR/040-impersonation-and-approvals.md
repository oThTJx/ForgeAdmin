# ADR-040: Support impersonation is time-boxed and four-eyes approvals are explicit

Status: Accepted (2026-12-18)
Date: 2026-12-18

## Context

Two different risks need two different controls. Support must act *as* a tenant
user to reproduce a defect, which without a limit becomes permanent, silent
access. The most dangerous control-plane writes (granting super-admin, granting
a deployment role) should not be possible on one person's authority alone, which
without a record becomes an unaccountable action.

## Decision

**Impersonation**

1. Only a platform administrator may start impersonation
   (`is_super_admin`); every other actor is refused with
   `impersonation_platform_admin_only`
   (`crates/modules/platform/forge-module-system/src/impersonation.rs`).
2. A request must carry a non-empty `reason` and `ticket`, a target tenant, and
   optionally a product instance. Missing reason or ticket fails
   (`impersonation_reason_required` / `impersonation_ticket_required`).
3. It defaults to **read-only**; write access requires an explicit
   `read_only = false`. The grant lasts `ttl_secs` (default 900 s) and is capped
   by a hard ceiling of one hour for any request
   (`crates/runtime/forge-auth/src/impersonation.rs`).
4. The grant is **stamped on the session**: the handler builds a session bound
   to the target tenant, attaches the grant via `SessionRecord::with_impersonation`
   (which re-validates), creates that session, and deletes the operator's
   previous session, so the operator cannot keep both identities at once
   (`crates/modules/platform/forge-module-system/src/routes/impersonation.rs`).
5. Audit is written **before** the session exists: a failed audit write must not
   grant access. Ending the session audits `impersonation.end` and returns the
   operator to the control shell.
6. The UI keeps the state visible: `ImpersonationBanner` renders while the
   identity payload says `impersonating`, showing ticket, reason, read-only and
   expiry (`apps/forge-admin/web/src/layout/ImpersonationBanner.tsx`).

**Four-eyes approvals**

7. The guard is opt-in per deployment (`FORGE_APPROVAL_REQUIRED`) and runs as
   middleware before the handler, so an approval is consumed only when the
   guarded write actually happens (`crates/modules/platform/forge-module-system/src/routes/mod.rs`).
8. Guarded writes are the role grant (`POST /admin/roles`,
   `PUT /admin/roles/{id}` → `deployment.role.grant`) and the account write
   `PUT /admin/users/{id}` → `user.super_admin.grant`; the request presents an
   approval with the `x-forge-approval-id` header.
9. An approval has a state machine (`requested | approved | rejected |
   consumed`), a one-hour TTL, and refuses self-approval: the approver must
   differ from the requester (`approval_self_forbidden`). Consumption is
   single-use, and a consumed, rejected or expired row cannot authorize a write
   (`crates/runtime/forge-admin-runtime/src/approvals.rs`).
10. Requests and decisions are audited (`approval.request`, `approval.approve`,
    `approval.reject`) by the HTTP routes
    (`crates/modules/platform/forge-module-system/src/routes/approvals.rs`), and
    the endpoints are documented in `apps/forge-admin/server/src/openapi/approvals.rs`.

## Consequences

- Impersonation cannot become silent access: it is platform-admin-only,
  time-boxed, read-only by default, session-stamped and audited before it
  exists.
- An operator who needs write access during support must ask for it explicitly,
  which makes the elevated case visible in the request and the audit trail.
- Four-eyes approval is a deployment choice; when it is off, the audit trail is
  still the only record, which is why turning it on is a configuration change
  and not a code change.
- The approval store is process-global and deployment-scoped today, so pending
  approvals do not survive a restart; persistence is the known follow-up rather
  than an implied guarantee.
- The grant's own predicates (`is_expired`, `allows_write`) are modelled and
  tested in `forge-auth` but no host path consumes them yet: today the session's
  own expiry and the audit trail are the enforced limits, and the read-only
  default is recorded on the session rather than enforced by a write guard.
