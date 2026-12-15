# Distribution overhaul: levels, commission modes, rewards, regions (design)

Status: Approved for implementation (2026-12-15)
Related: ADR-030, ADR-031, ADR-032 (new), `docs/DISTRIBUTION.md`, `docs/COMMERCE.md`

## Problem

The member distribution module is structurally sound (async outbox facts,
source namespace, tree/ledger/withdrawals, product catalog rules) but not
product-complete, and the audit found defects:

- P1: refund fallback reverses the whole refund per row, over-reversing
  multi-line orders.
- P1: Postgres withdrawal reads the balance without locking; concurrent
  requests can overdraw.
- P1: withdrawal decide/pay operate by id only; the memory backend has no RLS
  fallback, so tenant scoping must be explicit in the service contract.
- P1: the commission idempotency key lacks the commission kind, so new kinds
  would collide with order commissions.
- P2: the second-tier rate is derived by scaling the first rate
  (`second * hooked_first / first`), which cannot express per-receiver level
  rates or fixed amounts.
- P2: member overview auto-creates a distributor; joining must be explicit.
- Missing: distributor levels, auto up/down grading, percent/fixed commission
  modes, per-level product/SKU overrides, invite rewards, self-purchase
  rebates, regional agents, commission snapshots.

## Decision

Keep ownership boundaries (ADR-030): mall owns products/SKUs/orders and
publishes facts; distribution owns levels, rules, catalog overrides, regions,
the ledger and the network. Admin surfaces remain projections under the host
application.

### Commission kinds

`distribution_commission.kind`:

| kind | trigger | source_id | tier |
|------|---------|-----------|------|
| `order` | settled order line | `order_id` or `order_id#sku_id` | 1 or 2 |
| `self` | settled order, buyer is an active distributor | line source id | 0 |
| `invite` | successful bind | invitee member id | 0 |
| `region` | settled order with a region agent | `order_id` | 0 |

`source_module` stays `mall` for order/self/region; `invite` uses
`source_module = "distribution"`.

### Commission mode (percent | fixed)

- Tenant global `commission_mode` is the default interpretation.
- `percent`: `amount = base_cents * value / 10000` (floor).
- `fixed`: `amount = value * quantity`; line quantity comes from
  `OrderSettledV1.lines[].quantity`. The legacy whole-order fallback (no lines)
  uses quantity `1`.
- Rates are stored twice (bps pair and cents pair) on the tenant rule, levels
  and catalog rules, so switching the mode never corrupts existing values.
- Hooks apply to the percent pair only; fixed amounts are not hook-scaled.

### Resolution precedence

Per receiver and tier: **catalog exact level → catalog generic (level null) →
receiver level → tenant default**. A matched layer with `enabled = false`
skips the line for that receiver. A null value falls through to the next
layer. Priority matches mainstream practice: product/SKU custom commission
wins over level commission, which wins over the tenant default.

### Levels

`distribution_level` (tenant-defined, max 10):

- `rank` 1..10, unique per tenant; exactly one enabled `is_default` level.
- Rate overrides (nullable = inherit tenant): `first_bps/second_bps`,
  `first_cents/second_cents`, `self_bps/self_cents`,
  `invite_reward_cents`.
- Upgrade thresholds (nullable = not required; all non-null must hold):
  `min_commission_cents`, `min_team_sales_cents`, `min_direct_invites`,
  `min_team_size`.
- Validation: a non-default enabled level must set at least one threshold.

`distribution_member` gains `level_id` (null = default level),
`level_manual` (admin lock), `level_changed_at_unix_ms`.

Evaluation metrics (derived, no counters):

- commission = sum(`amount_cents - reversed_cents`) over all kinds.
- team_sales = sum(`base_cents`) of `kind = order` rows where
  `receiver_id = member` (downline order bases only).
- direct_invites = active members with `inviter_id = member`.
- team_size = descendants within `max_depth`.

Target = highest enabled level whose thresholds all hold. Evaluation runs after
a successful accrual (receivers + buyer), after a successful bind (inviter
chain up to `max_depth`), and through an admin re-evaluate action. When
`level_manual` is set, evaluation is skipped. Downgrades follow the same target
rule at those trigger points (no time-based scheduler).

### Invite reward

One-time fixed reward paid to the direct inviter when an invitee successfully
binds: `inviter level.invite_reward_cents`, else tenant
`invite_reward_cents`; `0` disables. Idempotent per
`(source_module = distribution, source_id = invitee, receiver = inviter,
kind = invite)`. Frozen for `frozen_days`, then released like other
commissions. Tier-2 order commission is not duplicated by this reward.

### Self-purchase rebate

When `rule.self_purchase_enabled` and the buyer is an active distributor, the
buyer earns the resolved self rate (level `self_*`, else tenant `self_*`) per
line, `kind = self`, `tier = 0`. Upline commissions are unaffected (additive).

### Regional agents

- Mall adds `OrderRegionV1 { province_code, city_code, district_code }`
  (`Option`) to `OrderSettledV1`, populated from the order address JSON keys
  of the same names; missing codes mean no region commission.
- `distribution_region_agent`: `(tenant_id, region_level, region_code)` unique;
  `region_level ∈ {province, city, district}`; `member_id` must be an active
  distributor; optional rate override (`mode inherit|percent|fixed` + bps/cents
  pair), otherwise tenant `region_*` defaults apply in the global mode.
- Accrual: for each present region code with an agent, pay one commission on the
  order (`base_cents = paid_cents`, fixed = one order unit) to that agent,
  `kind = region`, snapshot `region_level`. One member may hold several region
  levels and receives one row per level.

### Accounting and refunds

- Commission rows snapshot: `kind`, `level_id`, `commission_mode`,
  `region_level`, `product_id`, `sku_id`, `quantity`, `bps`, `amount_cents`.
- Idempotency unique key:
  `(tenant_id, source_module, source_id, receiver_id, kind, tier,
   region_level)` with `NULLS NOT DISTINCT`.
- Refund with lines: reverse each `order_id#sku_id` group proportionally to the
  line refund; reverse `kind = region` rows for the order separately.
- Refund without lines: allocate the refund across all matching rows
  proportional to each row's base over the **total base of the matching rows**
  (fixes the over-reversal defect), capped at each row's remaining amount.
- Invite rewards are never reversed by order refunds.

### Contract refactor

`CommissionAccrual` becomes:

- `accrue_settled(tenant, source_module, SettledOrder) -> Vec<CommissionRecord>`
- `reverse_order(tenant, source_module, order_id, refund_cents, lines) -> usize`

`on_paid`, `on_paid_line`, `on_refund`, `on_order_refunded` are removed (no
legacy shims). `DistributorService::bind` pays the invite reward inside the
same transaction/lock scope. Withdrawal decide/pay take `tenant_id` and filter
by it. Postgres withdrawal uses a guarded `UPDATE ... WHERE available_cents >=
$amount` and checks `rows_affected`.

New traits integrated into `MemberDistributionService`:
`LevelRules` (CRUD, set manual level, unlock + re-evaluate) and
`RegionAgents` (CRUD/list).

### APIs

Admin (`distribution.access` / `distribution.manage`):

- `GET|POST /admin/distribution/rule` (mode, rates, self, invite, region)
- `GET|POST|DELETE /admin/distribution/catalog` (+ `level_id`, `mode`, cents)
- `GET|POST|DELETE /admin/distribution/levels`
- `GET|POST|DELETE /admin/distribution/region-agents`
- `GET /admin/distribution/distributors` (level fields)
- `POST /admin/distribution/distributors/{member_id}/level`
- `POST /admin/distribution/distributors/{member_id}/level/reevaluate`
- `GET /admin/distribution/commissions` (+ `kind`, `region_level` filters)
- Withdrawal decide/pay unchanged in shape, tenant-scoped in service.

Member (Bearer `MemberPrincipal`):

- `GET /member/distribution` adds level, next level, progress, agent regions.
- `GET /member/distribution/commissions|ledger` gain pagination; commissions
  gain `kind`.
- Join/bind unchanged; `join` is the only place that creates a distributor
  (overview no longer auto-creates).

Every new route needs matching OpenAPI operation metadata
(`apps/forge-admin/server/src/openapi/ops/...`) or boot fails closed.

### Frontend

Distribution page tabs: 分销员 / 分销商品 / 等级 / 区域代理 / 佣金 / 提现 /
设置.

- Settings: mode switch, rates for the active unit (both stored), self rebate,
  invite reward, region defaults.
- Levels: table + modal (rank, name, default flag, rates, self, invite,
  thresholds).
- Catalog: level and mode selectors; values in the active unit.
- Region agents: region level/code, member picker, rate override.
- Distributors: level tag, manual level modal, re-evaluate action.
- Commissions: kind/mode/region columns and filters.
- zh/en i18n; TanStack Query keys per surface.

### Multi-tenancy and migration

New tables are tenant-owned (`tenant_id NOT NULL`) and therefore RLS-enforced
by the boot gate; no exemptions. The module baseline changes (new tables,
columns, unique keys); per repo policy there is no `ALTER` replay — recreate
development databases and document it in `UPGRADING.md`.

## Out of scope

Fraud/anti-collusion controls, notification delivery for level changes, payout
gateway integration, C-end storefront UI, invitation reward per downline sales
(only one-time bind reward), region assignment by name (codes only).

## Acceptance

- Levels CRUD + default level; distributors carry levels; manual lock; auto
  up/down at trigger points.
- Percent and fixed modes across tenant/level/catalog, per-level catalog
  overrides, fixed amount per item quantity.
- Invite reward, self rebate and regional agent commissions each accrue,
  reverse and appear in ledger/accounts with snapshots.
- Audit defects fixed: proportional refund fallback, atomic withdrawals,
  tenant-scoped decide/pay, kind-aware idempotency.
- Memory and Postgres contract tests cover the matrix; frontend checks and
  repo gates pass.

## Waves

- W1: schema + contract refactor + levels/dual mode/per-level catalog +
  refund/withdrawal fixes (green gates).
- W2: invite reward + self rebate + level evaluation engine and triggers.
- W3: regional agents + mall region contract.
- W4: admin/member APIs, UI, docs (DISTRIBUTION/COMMERCE/UPGRADING/CHANGELOG/
  ADR-032), full verification.
