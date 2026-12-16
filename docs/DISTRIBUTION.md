---
audience: developer
status: active
title: Member distribution (3-level tree, 2-tier commission)
---

# Member distribution (3-level tree, 2-tier commission)

`forge.module.distribution` provides a reusable member distribution network.
Business modules call the same contract with a `source_module` + `source_id`;
the mall uses `source_module = "mall"` and the order id (or `order_id#sku_id`
for line accrual).

## Tree and rules

- Every bound member is a distributor row with an invite code, inviter, depth
  (`1..=3`) and status.
- `max_depth` defaults to 3: self, direct, indirect. Binding a 4th layer fails.
- Cycles and self-binding are rejected; a member can bind only once.
- Commission is paid to two tiers: direct inviter (`first_bps`) and the
  inviter's inviter (`second_bps`). The 3rd layer can earn from its own downline
  but does not receive commission from a 4th-level buyer.
- Rules are tenant-scoped with an optional global default. Distribution is
  disabled by default; enable it in the Admin distribution settings.

## Commission modes and levels

- `distribution_rule.commission_mode` is `percent | fixed`: percent uses
  `line paid × bps / 10000`; fixed is per item (`value × quantity`).
- Levels (`distribution_level`, max 10) set direct/indirect rates, optional
  self-rebate and invite-reward rates, and upgrade thresholds. Levels and rates
  are enforced now; automatic up/down grading, invite payouts and self-rebate
  payouts land with the W2 wave (configuration surfaces are already stored). Every distributor
  has one level; new distributors join the default level. Operators can set a
  level manually, which locks the member out of automatic grading until cleared.
- Rates are stored twice (bps and cents); switching the mode does not corrupt
  stored values. Change applies to new orders only (commissions snapshot the
  applied mode and level).

## Catalog rules (per product / SKU)

Participation and rates can be overridden per subject and per level:

- Table key:
  `(tenant_id, source_module, subject_kind, subject_id, level_id)` where
  `level_id` null applies to every level, `subject_kind` is `product` or `sku`
  and `subject_id` is the source's own id (never a mall foreign key).
- `mode` is `inherit | percent | fixed`; a custom mode overrides the tenant
  mode for that subject.
- `enabled = false` excludes that subject. Null rate values inherit the next
  layer.
- Resolution per receiver and tier: **catalog exact level → catalog generic →
  receiver level → tenant rule** (SKU rows before product rows). The first
  explicit `enabled = false` skips the line.
- Idempotency is per `order_id#sku_id`; duplicate lines for the same SKU in one
  order collapse into one commission group.
- Each commission uses the receiver's own level: a level-1 distributor earns
  the level's direct rate as tier 1 and indirect rate as tier 2.
- Catalog rows never live in mall tables; mall remains the single master for
  products, SKUs and orders.

## Rewards and regional agents

- **Invite reward**: a successful bind pays the direct inviter a one-time fixed
  amount (`inviter level.invite_reward_cents`, else tenant
  `invite_reward_cents`), idempotent per invitee, frozen by `frozen_days`. It
  never duplicates the tier-2 order share.
- **Self-purchase rebate**: opt-in per tenant; a distributor buyer earns the
  level self rate (else tenant self rate) per line, `kind = self`. Upline
  commissions keep accruing (additive).
- **Regional agents**: `distribution_region_agent` binds one active distributor
  per `(tenant, region_level, region_code)`. A settled order pays one region
  commission per present region code (district → city → province), computed on
  the order paid amount with the assignment override mode/rate or the tenant
  `region_bps` / `region_cents` default. Region codes come from the mall order
  address (`province_code` / `city_code` / `district_code`); orders without
  codes and non-distributor buyers simply skip/settle without region pay.

## Commission lifecycle

1. `accrue_settled` handles one settled order in a single transaction. Lines
   use `source_id = "{order_id}#{sku_id}"`; empty `lines` fall back to the
   whole-order base with quantity 1. Rows snapshot kind, level, mode, quantity
   and product/SKU, and are idempotent per
   `(source_module, source_id, receiver, kind, tier, region_level)`.
2. `frozen_days > 0` puts commission in the frozen account; `release_due` moves it
   to available after the window. Account overview and withdrawal requests run
   the due release first, so a matured balance is spendable without a separate job.
3. Refunds call `reverse_order`. With line detail, each `order_id#sku_id` is
   reversed proportionally to that line's refund; without lines, the refund is
   allocated across the order's **distinct source bases** (not once per row),
   which avoids over-reversing multi-line orders.
4. Withdrawals: member applies from available balance (minimum + fee rules);
   pending reduces available; rejection returns it; approval then `paid` records
   the withdrawal and increments withdrawn totals.
5. Every balance change writes a `distribution_ledger` row.

## API

The route catalog in code is authoritative; the list below is a summary.

Admin (`distribution.access` / `distribution.manage`):

- `GET|POST /admin/distribution/rule`
- `GET|POST|DELETE /admin/distribution/catalog`
- `GET|POST /admin/distribution/levels`, `DELETE /admin/distribution/levels/{id}`
- `POST /admin/distribution/distributors/{member_id}/level` (manual, locks),
  `POST .../level/auto` (clear lock), `POST .../level/reevaluate`
- `GET|POST|DELETE /admin/distribution/region-agents`
- Commission list accepts `kind` (order | self | invite | region)
- `GET /admin/distribution/distributors`
- `GET /admin/distribution/commissions` (`source_module`, `source_id_prefix` filters)
- `GET /admin/distribution/withdrawals`
- `POST /admin/distribution/withdrawals/{id}/decide`
- `POST /admin/distribution/withdrawals/{id}/pay`

Member (Bearer `MemberPrincipal`):

- `GET /member/distribution`, `POST /member/distribution/join`
- `POST /member/distribution/bind`
- `GET /member/distribution/team`
- `GET /member/distribution/commissions`, `/ledger`
- `GET|POST /member/distribution/withdrawals`

Mall integration (transactional outbox + jobs, no synchronous call):

- paid order → mall stages `commerce.order.settled` v1; host enqueues
  `distribution.accrue_order`; the job calls
  `accrue_settled(tenant, "mall", SettledOrder{ lines, region, … })` (catalog /
  level / region resolution in one transaction; empty lines fall back to the
  order total).
- approved refund → mall stages `commerce.order.refunded` v1 (with optional
  line detail); host enqueues `distribution.reverse_order`; the job calls
  `on_order_refunded(tenant, "mall", order_id, refund_amount, lines)`.
- The tenant comes from the job envelope, never from the payload. Mall no longer
  compiles against or calls distribution; settlement succeeds even when the
  accrual job fails.
- The outbox relay only runs in a process with workers; a deployment without a
  worker does not accrue commissions.

## Tables

`distribution_rule`, `distribution_level`, `distribution_region_agent`,
`distribution_catalog_rule`,
`distribution_member` (with `level_id` / `level_manual`),
`distribution_account`, `distribution_commission` (with `kind`, level/mode
snapshots, `product_id` / `sku_id`), `distribution_ledger`,
`distribution_withdrawal`.

## UI

The Admin distribution page has distributors (with level assignment), a levels
tab (rates, default flag, upgrade thresholds), a distribution catalog tab
(per level and mode), a regional agents tab, commissions (kind/mode filters and
product/SKU columns), withdrawals and rule settings (global mode, self rebate,
invite reward, region defaults). Member routes are API-only because this repository
does not ship the C-end storefront shell.
