---
audience: developer
status: active
title: ADR index
---

# ADR index

Decision records. Only `docs/STANDARDS.md` outranks an Accepted ADR; when an ADR
and a how-to doc disagree, the ADR wins and the how-to is corrected.

| ADR | Decision | Status | Date |
|-----|----------|--------|------|
| [021](021-module-bundle-profile.md) | Five-noun composition: Module / Bundle / Profile / Seam / Contribution | Accepted; amended by ADR-030 | 2026-12-03 |
| [022](022-contribution-contract-metadata.md) | Capability contract metadata is Contribution-carried and subordinate | Accepted | 2026-12-05 |
| [023](023-module-api-surface.md) | Freeze the Module `-api` surface | Accepted | 2026-12-05 |
| [024](024-host-thinness-budget.md) | Host thinness budget and OpenAPI shard rules | Accepted | 2026-12-07 |
| [025](025-rust-native-runtime-boundaries.md) | Axum owns routing; typed services; TanStack Query owns page cache | Accepted | 2026-12-08 |
| [026](026-ai-model-gateway.md) | Unified AI model gateway via `AiGateway` + RouteKey | Accepted | 2026-12-09 |
| [027](027-payment-architecture.md) | Payment architecture and integration ownership | Accepted | 2026-12-09 |
| [028](028-rbac-role-model.md) | RBAC role model; menu/button authority; product-scoped roles; `data_scope` | Accepted; D3/D5 superseded; wildcard is `is_super_admin` only | 2026-12-10 |
| [029](029-member-authenticated-route-class.md) | Member routes use Bearer-only `MemberPrincipal` | Accepted | 2026-12-11 |
| [030](030-module-kind-and-app-scope.md) | ModuleKind, host-bound modules, application access scope | Accepted; amends ADR-021; amended 2026-12-17 (product entry from roles, no app grants), 2026-12-18 (TenantProduct instances) | 2026-12-14 |
| [031](031-foundational-multi-tenancy.md) | Multi-tenancy is a mandatory persistence dimension (RLS + tenant binding) | Accepted; amended 2026-12-17 (product system roles; single-mode platform binds Global), 2026-12-18 (TenantProduct scope + RLS) | 2026-12-14 |
| [032](032-distribution-commission-policy.md) | Distribution commission levels, modes, and kinds | Accepted | 2026-12-15 |
| [033](033-versioned-migrations.md) | Versioned migrations and expand-contract releases | Accepted | 2026-12-15 |
| [034](034-product-editions.md) | Product SKUs are profiles: platform console compiled out; frontend bundles generated per SKU | Accepted | 2026-12-17 |
| [035](035-layer-edge-exceptions.md) | Layer-edge exceptions are recorded in the dependency gate's allowlist with a reason and an ADR, and printed on every run | Accepted | 2026-12-18 |
| [036](036-config-scope-exclusivity.md) | Configuration scope is exclusive (`deployment` / `tenant` / `tenant_product`) with no cross-scope fallback, enforced by forced RLS | Accepted | 2026-12-18 |
| [037](037-webhook-delivery-semantics.md) | Webhook delivery is a durable queue keyed by event id: upsert-dedupe enqueue, capped exponential backoff, dead-letter state, HMAC-SHA256 signature | Accepted | 2026-12-18 |
| [038](038-usage-metering-and-quota.md) | Usage is idempotent `(tenant_product_id, event_id)` events plus a UTC daily aggregate; quota and rate checks are pure and quota-first | Accepted | 2026-12-18 |
| [039](039-scim-provisioning.md) | SCIM provisioning is a bearer-token (or platform-domain session) tenant-scoped idempotent upsert on `(tenant_id, external_id)`, audited per write | Accepted | 2026-12-18 |
| [040](040-impersonation-and-approvals.md) | Impersonation is platform-admin-only, read-only by default, time-boxed and session-stamped; four-eyes approvals guard the highest-risk control-plane writes | Accepted | 2026-12-18 |

## Conventions

- ADR 001–020 are archived under `docs/archive/research/architecture/`; the
  current set starts at number 021.
- `Status:` is one of `Proposed` / `Accepted` / `Superseded`; put the date on the
  `Date:` line.
- An ADR records context, decision, and consequences. Procedures, thresholds,
  route tables, and field lists live in `docs/ops/`, `docs/*.md`, or code.
- Superseded text stays in place with an explicit pointer; do not rewrite history.
- New ADR: next number, add a row here, and link it from the doc whose rule it
  changes.
