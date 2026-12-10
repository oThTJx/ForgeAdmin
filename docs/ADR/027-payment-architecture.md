# ADR-027: Payment architecture and integration ownership

Status: Accepted

Date: 2026-12-09

## Context

The initial payment surface stored a payment provider, one AppID, merchant
credentials, callbacks, and events as flat integration records. It could not
model multiple applications or merchants, did not create provider orders, and
left login and payment with separate AppID configuration.

Forge is under active development. The old payment surface has no compatibility
value and must be replaced rather than migrated.

## Decision

1. `forge-module-integrations` owns applications, merchant signing credentials,
   encrypted secret references, and provider trust keys.
2. `forge-module-integrations-api` exposes stable application, merchant, and
   trust-key contracts to other Modules.
3. `forge-module-payment-api` owns normalized payment DTOs, payer
   authentication, payable and settlement contracts, and the provider adapter
   interface.
4. `forge-module-payment` owns payment methods, attempts, notifications,
   refunds, callback orchestration, Outbox events, jobs, permissions, and Admin
   projections.
5. Provider SDKs live only in `crates/adapters/forge-payment-*`.
6. Business Modules provide payable snapshots and settlement sinks through
   `forge-module-payment-api`; the payment Module does not update business
   tables directly.
7. The same integration application record drives channel/login and payment.
8. Provider application and merchant identities are globally unique per
   provider. Cross-tenant sharing is not supported.
9. Trusted provider verification keys are separate from merchant signing
   credentials and select by provider key ID.
10. C-end payments require a payer-auth Seam and typed host slot.
11. Configuration uses one payment workbench; runtime operations use one
    separate operations surface.
12. There is no compatibility path for old payment cards, callbacks, event
    rows, or client payment fields. Migration removes them.

## Consequences

- Existing development payment data is discarded rather than migrated.
- Payment startup fails closed when required host slots, Module features,
  adapters, credentials, or payer authentication are unavailable.
- Payment adapters remain replaceable without changing business Modules.
- Providers can be added without adding a sixth architecture noun.
- Every payment callback is binding-specific and verified against a known
  application, merchant, tenant, amount, and currency.

## Amendment 2026-12-10 (hardening review)

- At most one live attempt may exist per `(tenant, source, payable)`; a second
  create reuses the live attempt, and a paid payable rejects further creation.
  The invariant is enforced by a partial unique index, not only application code.
- Merchant order numbers are generated inside provider limits (WeChat Pay
  `out_trade_no` is 6-32 characters).
- Trusted provider keys are selected only inside their configured validity
  window; rotation cannot leave an expired key usable.
- Read and refund paths use the attempt snapshot as the amount authority; only
  ownership is re-resolved from the payable.
