# ADR-039: SCIM provisioning is a bearer-authorized, tenant-scoped upsert

Status: Accepted (2026-12-18)
Date: 2026-12-18

## Context

An Identity Provider provisions users out of band from the admin UI: it holds no
session, retries aggressively, and addresses tenants it does not otherwise know.
Accepting only a cookie session would force a human in the loop; accepting only a
shared bearer token without a tenant boundary would let one IdP write into every
tenant. Provisioning also has to be idempotent, because IdPs resend the same
create.

## Decision

1. **Two authenticated callers, one endpoint.** `POST /admin/scim/Users`
   accepts either an admin session from the platform domain or a request bearing
   the configured SCIM token. The token comes from `FORGE_SCIM_TOKEN`; without a
   configured token the bearer path stays closed and the endpoint answers
   `scim_token_not_configured`.
2. **Exact, prefix-aware comparison.** Only an `Authorization: Bearer <token>`
   header is considered, and the token is compared in constant time. A wrong
   token, a missing header and a non-Bearer scheme all fail
   (`crates/modules/platform/forge-module-system/src/routes/scim.rs`).
3. **Tenant-scoped upsert.** The request body names the tenant; the row set is
   `forge_scim_users`, keyed `(tenant_id, external_id)`, holding the resolved
   `user_id`, `active`, `user_name` and `email`. An empty tenant is rejected. The
   same external id therefore maps to at most one account per tenant, and a
   resend updates instead of creating
   (`crates/modules/platform/forge-module-system/src/pg_catalog/pg_scim.rs`).
4. **Audited as provisioned.** Every successful upsert appends one audit row on
   resource `scim.users` with action `scim.user.upsert`, the acting identity
   (`scim:bearer` for the token path, the admin user id for the session path),
   the subject tenant, and the payload `{external_id, action, user_id,
   revoke_sessions}`.
5. **Session revocation is part of the result.** The upsert outcome reports
   whether the account's sessions were revoked (for example on deactivation), so
   the caller can rely on the write being effective immediately rather than at
   the next login.

## Consequences

- The IdP needs one long-lived token and no interactive session; rotating the
  token is an environment change, not a data migration.
- No cross-tenant write path exists: the token authorizes the endpoint, the body
  selects one tenant, and the primary key keeps the mapping tenant-local.
- The token is a bearer credential: leaking it allows provisioning in any
  tenant, so it is a deployment secret and not a per-tenant key.
- SCIM state lives beside the account store instead of in a second directory;
  the admin session path and the token path converge on the same upsert.
