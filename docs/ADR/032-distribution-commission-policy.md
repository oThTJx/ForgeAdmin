# ADR-032: Distribution commission policy (levels, modes, kinds)

Status: Accepted (2026-12-15)
Date: 2026-12-15
Supersedes: none; extends ADR-030 (ownership) and ADR-031 (tenancy).

## Context

The member-network distribution module accrued whole-order or per-line
commissions at tenant-default bps only. Product operation needs distributor
levels, percent/fixed commission modes, per-level product/SKU overrides, invite
rewards, self-purchase rebates and regional agents, while mall remains the sole
owner of products and orders.

## Decision

### Commission kinds and idempotency

`distribution_commission.kind ∈ {order, self, invite, region}` with tier `0..=2`.
The unique key is
`(tenant_id, source_module, source_id, receiver_id, kind, tier, region_level)`
using `NULLS NOT DISTINCT`, so kinds cannot collide and non-region rows dedupe
with a null region level.

### Commission mode

- The tenant `commission_mode` is the default interpretation: `percent`
  (`base_cents × bps / 10000`) or `fixed` (value × line quantity).
- Levels and catalog rules store both bps and cents pairs; switching the mode
  never corrupts stored values. Catalog rules may override the mode.
- Fixed amounts are per item; the no-line fallback uses quantity 1.
- Distribution hooks apply to percent rates only.

### Resolution precedence

Per receiver and tier: **catalog exact level → catalog generic (level null) →
receiver level → tenant rule**. SKU rules precede product rules inside the
catalog layers. A reached layer with `enabled = false` skips the line; a null
value inherits the next layer. Product/SKU custom commission wins over level
commission, matching mainstream practice.

### Rates by receiver, not buyer

Each commission row uses the **receiver's** level and tier value: a level-1
distributor earns 5% as direct inviter and 3% as indirect; a level-2 distributor
earns 6% / 4%. The previous hook-based second-rate scaling is removed.

### Invite reward, self rebate, region

- Invite reward: one-time fixed amount to the direct inviter on a successful
  bind, idempotent per invitee; it never duplicates the tier-2 order share.
- Self-purchase rebate: opt-in per tenant, paid to the buyer per line at the
  buyer's level self rate; upline commissions are additive and unchanged.
- Regional agent: one agent per `(tenant, region_level, region_code)`; orders
  pay one region commission per present region level, computed on the order
  paid amount. Region codes come from the mall address
  (`province_code/city_code/district_code`).

### Refunds

Line refunds reverse each `order_id#sku_id` group proportionally. Without line
detail, the refund is allocated across distinct source bases, fixing the prior
over-reversal of multi-line orders. Invite rewards are not refunded.

### Snapshots

Every commission row snapshots `kind`, `level_id`, `commission_mode`,
`region_level`, `quantity`, `product_id`, `sku_id`. Rule changes apply to new
orders only.

## Implementation status

- W1 (landed): kinds/idempotency, percent/fixed modes, level model and manual
  assignment, per-level catalog overrides, order accrual, refund allocation,
  withdrawal fixes, admin/member APIs and UI contract.
- W2 (landed): invite reward payout, self-purchase payout, automatic level
  up/down evaluation with accrual/bind/reevaluate triggers and progress metrics.
- W3 (landed): regional agents (district/city/province), mall `OrderRegionV1`
  on the settled event, region refunds and admin surfaces.

## Consequences

- Mall publishes facts only; distribution owns policy and the ledger.
- Tenant baseline changes; development databases are recreated (no ALTER
  replay).
- Level evaluation (auto up/down) derives metrics from existing tables at
  accrual/bind trigger points; no denormalized counters.
