---
audience: developer
status: active
title: Commerce (single + multi merchant)
---

# Commerce (single + multi merchant)

`forge.module.mall` ships a standard commerce core: merchants, catalog, SKU
inventory, checkout, order lifecycle, refunds, merchant ledger and settlement.
It is independent of `forge.module.distribution`; commissions here are the
platform's merchant commission, not an affiliate tree.

## Operating modes

| Mode | Configuration | Behaviour |
|------|---------------|-----------|
| Single merchant | `FORGE_MALL_MODE=single` (default) | Every product and order is forced to `FORGE_MALL_DEFAULT_MERCHANT` (default `default`). The merchant is seeded on boot. Creating another merchant is rejected. |
| Multi merchant | `FORGE_MALL_MODE=multi` | Merchants are managed explicitly. One checkout is split into one order per merchant, each paid, shipped and settled independently. |

The Admin UI reads `mode` and `default_merchant` from `GET /admin/mall/merchants`.

Each merchant owns one currency (default `CNY`). Product tax is `tax_bps`;
products may reference a brand and a freight template. A checkout must not mix
merchant currencies. Coupons and full-reduction rules also carry a currency and
must match the checkout. Merchant currency is locked once products exist.

Members have growth, points and a level (highest active level whose
`min_growth` is reached). Levels grant an order discount in basis points; points
can be redeemed at checkout (1 point = 1 cent, capped by the remaining amount)
and are earned on payment (1 point per currency unit paid). Daily sign-in awards
points and is idempotent per tenant/member/day.

## Data model

| Table | Purpose |
|-------|---------|
| `mall_merchant` | Merchant profile, commission, status, single currency |
| `mall_brand` | Brand name/logo, tenant scoped |
| `mall_freight_template` | Base freight + free-over threshold |
| `mall_full_reduction` | Threshold/discount rules per merchant subtotal |
| `mall_flash_sale` / `mall_flash_item` | Time window, SKU flash price, quota and per-member limit |
| `mall_group_activity` / `mall_group_record` / `mall_group_member` | Group-buy price, member target, per-member starts, expiry and success state |
| `mall_bargain_activity` / `mall_bargain_record` / `mall_bargain_help` | Starting/floor price, deterministic per-helper reduction and help limit |
| `mall_points_activity` / `mall_points_redeem` | Points cost, stock, per-member limit and redemption-to-order link |
| `mall_member_level` | Growth threshold + order discount |
| `mall_member_account` / `mall_member_ledger` | Member growth/points account and ledger |
| `mall_signin_log` | Daily sign-in idempotency and streak |
| `mall_category` | Category tree (`parent_id`) |
| `mall_product` | SPU with images, status (`draft/on_sale/off_sale/archived`), version |
| `mall_sku` | Price, compare-at, cost, `stock`, `reserved`, spec JSON, code |
| `mall_inventory_ledger` | Append-only stock/reservation changes (`order_reserve`, `order_ship`, `order_cancel_release`, `refund_restock`, `manual`) |
| `mall_order` | Order header: order/checkout numbers, statuses, amounts, address, tenant, version |
| `mall_order_item` | Snapshot of product title, SKU code, unit price, quantity, refunded quantity |
| `mall_order_event` | Order timeline |
| `mall_order_payment` | Recorded payment attempts (`manual` or external provider reference) |
| `mall_shipment` | Carrier and tracking number |
| `mall_refund` | Refund request and decision |
| `mall_merchant_ledger` | Merchant balance entries |
| `mall_settlement` | Settled ledger window |
| `mall_cart_item` | Persistent member cart (selected flag per line) |
| `mall_coupon` / `mall_coupon_claim` | Coupon definitions and per-member claims |
| `mall_return_request` | Return/RMA workflow with inspection and refund link |
| `mall_review` | Verified reviews with moderation and reply |
| `mall_invoice_request` | Invoice requests and issued document URL |
| `mall_shipment_event` | Logistics timeline events |

`stock` is sellable inventory; `reserved` is inventory held by unpaid or
unshipped orders. Checkout moves `quantity` from `stock` to `reserved`.

## Order lifecycle

```
pending_payment --pay--> paid --ship--> shipped --deliver--> completed
       |                    |                 |
       +------ cancel ------+                 |
                            +----- refund -----+
```

- **Checkout** (`POST /mall/orders`, member bearer): merges duplicate SKU lines,
  validates product/SKU/merchant status, tenant ownership, currency and stock,
  reserves inventory, then applies (in order) member-level discount, coupon,
  full-reduction rules, active flash-sale pricing (with quota and per-member
  limit), optional points redemption, freight and tax, and inserts one order per
  merchant transactionally. Flash quota is reserved atomically and restored when
  an unpaid order is cancelled. Unpaid orders expire after 30 minutes
  when the order lists are read; expiry cancels, releases stock and restores a
  fully-cancelled checkout's coupon claim. Retrying the same
  `(buyer_id, checkout_no, tenant_id)` returns the existing orders. The unique
  index is `(buyer_id, checkout_no, merchant_id, tenant_id)`.
- **Marketing orders**: group-buy and bargain claims place the order through the
  same checkout with a server-resolved `CheckoutPromotion` (exactly one SKU,
  quantity 1, overridden unit price). The activity price is read from the record,
  never from the client. Points redemption places a zero-price, free-shipping
  order, deducts points and activity stock atomically, marks it paid through the
  `points` provider and restores everything if payment fails.
- **Cart checkout** (`POST /mall/orders/from-cart`) uses selected cart lines and
  clears them after the orders commit.
- `POST /mall/cart/items`, cart select/remove endpoints manage the persistent
  cart; unavailable lines stay visible but fail checkout until fixed.
- `mall_coupon_claim` is consumed atomically by checkout; claim quota is counted
  at claim time, discount is allocated pro-rata across merchant orders.
- **Pay** (`POST /admin/mall/orders/{id}/pay`): amount must equal `payable_cents`.
  Writes a payment row, credits the merchant ledger and debits commission.
- **Ship**: only paid orders; releases reservation and records a shipment.
- **Deliver**: only shipped orders; completes the order and shipment.
- **Cancel**: only `pending_payment`; restores stock and releases reservation.
  Paid orders must be refunded instead.
- **Refund**: requested against an order (optionally an order item). An item
  refund must carry a positive `quantity`; a whole-order refund omits the item
  and restocks every remaining unit. Approval re-checks the remaining paid
  amount, restocks returned quantity, debits the merchant ledger and reverses
  commission proportional to the original charge.
  Rejected requests only append an event. When the payment came through the
  payment module, approval first calls the gateway refund with the mall refund
  id as idempotency key.
- **Return/RMA**: member requests quantity/reason; admin approves, receives and
  inspects. Inspecting with `create_refund` creates and approves the linked
  refund automatically, returning stock and money together.
- **Payment bridge**: `mall` is a payment payable source. The payment module
  resolves unpaid mall orders and calls the settlement sink on provider success;
  the sink amounts/currency must match and is idempotent.
- **Notifications**: paid/shipped/delivered/cancelled/refund events publish an
  in-app member message through the messaging module when it is enabled.
- **Distribution**: `mark_paid` and an approved refund stage
  `commerce.order.settled` / `commerce.order.refunded` in the same Postgres
  transaction as the order write. The outbox relay publishes them; the host
  listener (only when mall + distribution are both enabled) enqueues
  `distribution.accrue_order` / `distribution.reverse_order`. The job carries
  the tenant in its envelope; business payloads carry no tenant field. A
  distribution failure stays in its job/ledger and never fails the settlement.
  This path requires a worker/relay process; see [`DISTRIBUTION.md`](DISTRIBUTION.md).

## Settlement

`GET /admin/mall/merchants/{id}/balance` returns the unsettled ledger sum and
rows. `POST /admin/mall/settlements` marks every unsettled ledger row for the
merchant as settled and stores a gross / commission / refund / net summary.
Entries and settlements carry the order tenant: a tenant operator sees and
settles only its own tenant's ledger, while platform operators without a tenant
context see everything. A period cannot be settled twice for the same
merchant + tenant + window.

## HTTP surfaces

The route catalog in code is authoritative; the tables below are a summary.

Admin (protected, permissions in parentheses):

| Method | Path | Permission |
|--------|------|------------|
| GET/POST | `/admin/mall/merchants` | `mall.access` / `mall.merchant.manage` |
| GET/POST | `/admin/mall/categories` | `mall.access` / `mall.product.manage` |
| GET/POST | `/admin/mall/products` | `mall.access` / `mall.product.manage` |
| GET/POST | `/admin/mall/brands` | `mall.access` / `mall.product.manage` |
| GET/POST | `/admin/mall/freight-templates` | `mall.access` / `mall.product.manage` |
| GET/POST | `/admin/mall/flash-sales` | `mall.access` / `mall.promotion.manage` |
| GET/POST | `/admin/mall/group-activities` | `mall.access` / `mall.promotion.manage` |
| GET | `/admin/mall/group-records` | `mall.access` |
| GET/POST | `/admin/mall/bargain-activities` | `mall.access` / `mall.promotion.manage` |
| GET | `/admin/mall/bargain-records` | `mall.access` |
| GET/POST | `/admin/mall/points-activities` | `mall.access` / `mall.promotion.manage` |
| GET/POST | `/admin/mall/full-reductions` | `mall.access` / `mall.promotion.manage` |
| GET/POST | `/admin/mall/member-levels` | `mall.access` / `mall.member.manage` |
| GET | `/admin/mall/member-accounts` | `mall.access` |
| GET | `/admin/mall/products/{id}` | `mall.access` |
| POST | `/admin/mall/products/{id}/status` | `mall.product.manage` |
| POST | `/admin/mall/inventory/{sku_id}/adjust` | `mall.inventory.adjust` |
| GET | `/admin/mall/orders`, `/orders/{id}` | `mall.access` |
| POST | `/admin/mall/orders/{id}/pay\|ship\|deliver\|cancel` | `mall.order.manage` |
| GET/POST | `/admin/mall/refunds` | `mall.access` / `mall.refund.manage` |
| POST | `/admin/mall/refunds/{id}/decide` | `mall.refund.manage` |
| GET | `/admin/mall/merchants/{id}/balance` | `mall.access` |
| GET/POST | `/admin/mall/settlements` | `mall.access` / `mall.settlement.manage` |
| GET/POST | `/admin/mall/coupons` | `mall.access` / `mall.promotion.manage` |
| GET | `/admin/mall/returns`, `POST /returns/{id}/decide` | `mall.access` / `mall.refund.manage` |
| GET | `/admin/mall/reviews`, `POST /reviews/{id}/moderate` | `mall.access` / `mall.review.manage` |
| GET | `/admin/mall/invoices`, `POST /invoices/{id}/decide` | `mall.access` / `mall.invoice.manage` |
| GET | `/admin/mall/reports/sales` | `mall.access` |
| GET/POST | `/admin/mall/orders/{id}/shipment-events` | `mall.access` / `mall.order.manage` |

Member storefront (Bearer `MemberPrincipal`, ADR-029):

`GET /mall/flash-sales`, `GET /mall/account`, `POST /mall/account/signin`, `GET /mall/account/ledger`,
`GET /mall/categories`, `GET /mall/products`, `GET /mall/products/{id}`,
`GET|POST /mall/orders`, `GET /mall/orders/{id}`,
`POST /mall/orders/{id}/cancel`, `POST /mall/orders/from-cart`,
`GET /mall/cart`, `POST /mall/cart/items`, `POST /mall/cart/items/{sku}/select`,
`DELETE /mall/cart/items/{sku}`, `GET /mall/coupons`, `POST /mall/coupons/claim`,
`GET /mall/products/{id}/reviews`, `POST /mall/reviews`,
`GET|POST /mall/invoices`, `GET|POST /mall/returns`,
`GET /mall/group-activities`, `POST /mall/group-activities/{id}/start`,
`GET /mall/group-records`, `GET /mall/group-records/{id}`,
`POST /mall/group-records/{id}/join|order`,
`GET /mall/bargain-activities`, `POST /mall/bargain-activities/{id}/start`,
`GET /mall/bargain-records`, `GET /mall/bargain-records/{id}`,
`POST /mall/bargain-records/{id}/help|order`, `GET /mall/points-activities`,
`POST /mall/points-activities/{id}/redeem`,
`GET /mall/orders/{id}/shipment-events`.

Member routes are contributed only when `forge.module.member` is enabled in the
Profile. Member reads use `member_visible`: the member's own tenant's rows plus
the shared platform catalog (`tenant_id IS NULL`), and a member can never order
another tenant's product. Operator reads are narrower — see Tenancy.

## Tenancy

Rows carry `tenant_id`. Tenant operators write their own tenant; platform
admins with an active tenant context write that tenant; platform admins without
context keep an existing row's owner and create global rows. Operator reads use
`mall_visible`: a tenant-scoped operator sees only rows stamped with its own
tenant, while the wildcard principal without a tenant context (and a
non-tenant-scoped deployment, which has no tenant dimension) sees every row,
global ones included. A tenant operator therefore never sees another tenant's
rows or platform rows. See [`ops/MULTI-TENANCY.md`](ops/MULTI-TENANCY.md).

## Extensibility boundaries

- Prices are integer minor units (`Money = i64`); the schema already carries
  discount and shipping amounts for promotions and logistics extensions.
- Payment providers are recorded as external references. A real gateway can
  create `mall_order_payment` rows through the same `mark_paid` path from a
  webhook handler without changing order semantics.
- Product images are URLs; upload uses the storage module.
- Group-buy and bargain records are per-member state machines; a scheduled job can
  flip expired records through `list_*_records`, which performs the same expiry
  transition as member reads.

### Deliberately deferred

| Capability | Extension point |
|------------|-----------------|
| Carrier API polling and labels | `mall_shipment_event` is the inbound seam; add provider jobs |
| Jurisdiction tax rules | Product `tax_bps` is the current seam; add region tables |
| PDF invoice rendering | Invoice requests store an issued URL; rendering belongs to a document service |
| FX conversion | Merchants are single-currency; cross-currency conversion is intentionally absent |
| C-end storefront shell | This repository ships Admin UI + member APIs; a storefront is a separate app |

## Operations

- Run migrations once; `mall_merchant`/`mall_category` seed `default` on first
  boot and single mode seeds `FORGE_MALL_DEFAULT_MERCHANT` when missing.
- The default Admin profile enables `forge.module.mall` through
  `bundles/commerce.bundle.toml`; the `module-mall` feature (part of the server
  defaults) also enables the Postgres store. Other profiles add the feature and
  a Bundle row.
- Regenerate the Admin schema/active keys for that profile
  (`cargo run -p forge-admin-server --bin export-admin-schema --features module-mall -- <path>`
  then `pnpm -C apps/forge-admin/web generate:admin-spec`) so `biz.mall` activates.
- Tests: `cargo test -p forge-module-mall --features postgres,payment` exercises
  the in-memory store and payment bridge (lifecycle, idempotency, tenant
  isolation, multi-merchant split, refund limits, inventory guards, cart,
  coupons, flash sale, group-buy success/claim-once, bargain floor/help limits,
  points deduction/limit, returns, reviews, invoices, reports, notifications).
