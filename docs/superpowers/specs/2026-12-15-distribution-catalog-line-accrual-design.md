# Distribution catalog rules + line accrual (design)

Status: Approved for implementation (2026-12-15)
Related: ADR-030, ADR-031, `docs/DISTRIBUTION.md`

## Problem

Member distribution is structurally sound (async facts, `source_module`,
tree/ledger/withdrawals) but not product-complete:

- Commission uses tenant-default bps on whole-order `paid_cents` only.
- Mall already publishes `OrderSettledV1.lines` (product/sku); the job ignores them.
- There is no catalog participation / per-SKU override table.
- Docs claimed product-level config already lived in distribution tables.

## Decision

Keep ownership boundaries:

- **Mall** owns products, SKUs, orders, lines; publishes facts only.
- **Distribution** owns network, ledger, and **catalog rules** keyed by
  `(tenant_id, source_module, subject_kind, subject_id)`.
- **Admin “分销商品 / 分销订单”** are projections under the host app, not a
  second master dataset.

### Catalog rule

- `subject_kind`: `product` | `sku`
- `enabled`: when false, that subject does not accrue (sku wins over product)
- `first_bps` / `second_bps`: nullable; null inherits the next layer
- Resolution per line: `sku rule → product rule → tenant rule`
  - missing catalog row = inherit
  - any matched layer with `enabled=false` = skip line
  - tenant `enabled=false` = skip all (unchanged)

### Accrual

- Prefer lines from `OrderSettledV1`. Each line accrues with
  `source_id = "{order_id}#{sku_id}"` and stores `product_id` / `sku_id` on the
  commission row.
- Empty `lines` → legacy whole-order path (`source_id = order_id`).
- Idempotent unique key remains
  `(tenant_id, source_module, source_id, receiver_id, tier)`.

### Refund

- Extend `OrderRefundedV1` with optional `lines` (`product_id`, `sku_id`,
  `refund_cents`).
- When lines present: reverse each `order_id#sku_id` proportionally to that
  line’s refund.
- When lines empty: reverse all commissions for `source_id = order_id` **or**
  `source_id LIKE order_id#%'`, using each row’s `base_cents` (existing formula).

### Multi-app

One plugin, many sources. Catalog and commissions always carry `source_module`.
Menus stay under each host application (R8).

## Out of scope

Ranks, team performance bonuses, cookie attribution windows, CPS plan revival,
embedding commission fields into mall tables.

## Acceptance

- Catalog CRUD Admin API + mall-app “分销商品” tab.
- Settled orders with lines accrue per SKU using resolved bps.
- Disabled SKU/product skips that line only.
- Refunds with lines reverse the matching line commissions.
- Docs match the tree; ADR-030 past-tense / honest wording.
