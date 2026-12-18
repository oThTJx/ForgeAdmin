//! In-memory commerce store (unit tests / examples).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use super::*;

#[derive(Clone)]
struct CartRow {
    id: String,
    tenant_id: String,
    buyer_id: String,
    sku_id: String,
    quantity: i32,
    selected: bool,
    updated_at_unix_ms: u64,
}

#[derive(Default)]
struct State {
    merchants: BTreeMap<String, Merchant>,
    categories: BTreeMap<String, Category>,
    flash_sales: BTreeMap<String, FlashSale>,
    group_activities: BTreeMap<String, GroupActivity>,
    group_records: BTreeMap<String, GroupRecord>,
    group_members: BTreeMap<(String, String), GroupMember>,
    bargain_activities: BTreeMap<String, BargainActivity>,
    bargain_records: BTreeMap<String, BargainRecord>,
    bargain_helps: BTreeMap<String, BargainHelp>,
    points_activities: BTreeMap<String, PointsActivity>,
    points_redeems: BTreeMap<String, PointsRedeem>,
    full_reductions: BTreeMap<String, FullReduction>,
    member_levels: BTreeMap<String, MemberLevel>,
    member_accounts: BTreeMap<(String, String), MemberAccount>,
    member_ledger: Vec<MemberLedgerEntry>,
    signins: BTreeMap<(String, String, String), i64>,
    brands: BTreeMap<String, Brand>,
    freight_templates: BTreeMap<String, FreightTemplate>,
    products: BTreeMap<String, ProductView>,
    inventory: Vec<InventoryLedger>,
    orders: BTreeMap<String, OrderView>,
    refunds: BTreeMap<String, Refund>,
    ledger: Vec<MerchantLedgerEntry>,
    settlements: Vec<Settlement>,
    cart: BTreeMap<(String, String, String), CartRow>,
    coupons: BTreeMap<String, Coupon>,
    claims: BTreeMap<String, CouponClaim>,
    reviews: BTreeMap<String, Review>,
    invoices: BTreeMap<String, InvoiceRequest>,
    shipment_events: BTreeMap<String, ShipmentEvent>,
    returns: BTreeMap<String, ReturnRequest>,
    outbox: Vec<forge_contracts::events::EventEnvelope>,
}

#[derive(Clone, Default)]
pub struct MemoryCommerceStore {
    states: Arc<Mutex<BTreeMap<String, Arc<Mutex<State>>>>>,
}

impl MemoryCommerceStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<dyn CommerceStore> {
        Arc::new(Self::new())
    }

    /// Per-TenantProduct state partition. Context-free legacy callers (unit
    /// tests/scaffolding) share the unscoped partition; product-scoped requests
    /// never see another instance's rows.
    fn scope_state(&self) -> Arc<Mutex<State>> {
        let key = forge_kernel::core::current_tenant_product_id()
            .unwrap_or_else(|| "__unscoped__".to_string());
        let mut states = self.states.lock().expect("commerce scopes");
        states
            .entry(key)
            .or_insert_with(|| Arc::new(Mutex::new(State::default())))
            .clone()
    }

    /// Staged outbox events (memory twin of `forge_outbox`), for tests.
    pub fn outbox_events(&self) -> Vec<forge_contracts::events::EventEnvelope> {
        let state_handle = self.scope_state();
        let state = state_handle.lock().expect("commerce");
        state.outbox.clone()
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn id(prefix: &str) -> String {
    format!("{prefix}_{}", Uuid::new_v4().simple())
}

fn resolve_level(
    levels: &BTreeMap<String, MemberLevel>,
    tenant_id: &str,
    growth: i64,
) -> Option<MemberLevel> {
    levels
        .values()
        .filter(|level| {
            level.status == "active"
                && level.min_growth <= growth
                && (level.tenant_id.as_deref() == Some(tenant_id) || level.tenant_id.is_none())
        })
        .max_by_key(|level| level.min_growth)
        .cloned()
}

fn day_key(now_ms: u64) -> String {
    let date = time::OffsetDateTime::from_unix_timestamp((now_ms / 1000) as i64)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn group_view(state: &State, record: &GroupRecord) -> GroupRecordView {
    let activity = state
        .group_activities
        .get(&record.activity_id)
        .cloned()
        .unwrap_or_else(|| GroupActivity {
            id: record.activity_id.clone(),
            name: String::new(),
            sku_id: String::new(),
            group_price_cents: 0,
            required_members: record.required_members,
            limit_per_member: 0,
            duration_hours: 0,
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 0,
            status: "disabled".into(),
            tenant_id: None,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        });
    let mut members: Vec<GroupMember> = state
        .group_members
        .values()
        .filter(|member| member.record_id == record.id)
        .cloned()
        .collect();
    members.sort_by_key(|member| member.joined_at_unix_ms);
    GroupRecordView {
        record: record.clone(),
        activity,
        members,
    }
}

fn bargain_view(state: &State, record: &BargainRecord) -> BargainRecordView {
    let activity = state
        .bargain_activities
        .get(&record.activity_id)
        .cloned()
        .unwrap_or_else(|| BargainActivity {
            id: record.activity_id.clone(),
            name: String::new(),
            sku_id: String::new(),
            first_price_cents: 0,
            floor_price_cents: 0,
            min_reduce_cents: 0,
            max_reduce_cents: 0,
            help_max_count: 0,
            duration_hours: 0,
            starts_at_unix_ms: 0,
            ends_at_unix_ms: 0,
            status: "disabled".into(),
            tenant_id: None,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        });
    let mut helps: Vec<BargainHelp> = state
        .bargain_helps
        .values()
        .filter(|help| help.record_id == record.id)
        .cloned()
        .collect();
    helps.sort_by_key(|help| help.created_at_unix_ms);
    BargainRecordView {
        record: record.clone(),
        activity,
        helps,
    }
}

fn reduce_amount(record_id: &str, helper_id: &str, activity: &BargainActivity) -> i64 {
    let range = activity.max_reduce_cents - activity.min_reduce_cents + 1;
    if range <= 1 {
        return activity.min_reduce_cents;
    }
    let mut hash: u64 = 1469598103934665603;
    for byte in record_id.bytes().chain(helper_id.bytes()) {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    activity.min_reduce_cents + (hash % range as u64) as i64
}

fn redeem_points_in_state(
    state: &mut State,
    tenant_id: &str,
    member_id: &str,
    activity_id: &str,
    order_id: &str,
) -> CommerceResult<()> {
    let activity = state
        .points_activities
        .get_mut(activity_id)
        .ok_or(CommerceError::NotFound)?;
    if activity.status != "active" || activity.stock <= 0 {
        return Err(CommerceError::Conflict(
            "points activity is not available".into(),
        ));
    }
    let redeemed = state
        .points_redeems
        .values()
        .filter(|row| {
            row.tenant_id == tenant_id
                && row.member_id == member_id
                && row.activity_id == activity_id
        })
        .count();
    if redeemed >= activity.per_member_limit as usize {
        return Err(CommerceError::Conflict(
            "points activity member limit reached".into(),
        ));
    }
    let account = state
        .member_accounts
        .get_mut(&(tenant_id.to_string(), member_id.to_string()))
        .ok_or_else(|| CommerceError::Conflict("insufficient points".into()))?;
    if account.points < activity.points_cost {
        return Err(CommerceError::Conflict("insufficient points".into()));
    }
    account.points -= activity.points_cost;
    account.version += 1;
    account.updated_at_unix_ms = now_ms();
    activity.stock -= 1;
    let points_cost = activity.points_cost;
    let activity_name = activity.name.clone();
    state.member_ledger.push(MemberLedgerEntry {
        id: id("mlg"),
        tenant_id: tenant_id.to_string(),
        member_id: member_id.to_string(),
        kind: "points_redeem".into(),
        growth_delta: 0,
        points_delta: -points_cost,
        order_id: Some(order_id.to_string()),
        note: Some(activity_name),
        created_at_unix_ms: now_ms(),
    });
    let redeem = PointsRedeem {
        id: id("prd"),
        activity_id: activity_id.to_string(),
        tenant_id: tenant_id.to_string(),
        member_id: member_id.to_string(),
        order_id: order_id.to_string(),
        points: points_cost,
        created_at_unix_ms: now_ms(),
    };
    state.points_redeems.insert(redeem.id.clone(), redeem);
    Ok(())
}

fn coupon_discount(coupon: &Coupon, subtotal: Money) -> CommerceResult<Money> {
    coupon.discount(subtotal, now_ms())
}

fn claim_view(coupon: &Coupon, claim: &CouponClaim) -> CouponClaimView {
    CouponClaimView {
        claim: claim.clone(),
        coupon: coupon.clone(),
    }
}

fn cart_view(state: &State, row: &CartRow) -> Option<CartItemView> {
    let (product, sku) = state.products.values().find_map(|view| {
        view.skus
            .iter()
            .find(|sku| sku.id == row.sku_id)
            .map(|sku| (view.product.clone(), sku.clone()))
    })?;
    let merchant_active = state
        .merchants
        .get(&product.merchant_id)
        .is_some_and(|merchant| merchant.status == "active");
    Some(CartItemView {
        id: row.id.clone(),
        sku_id: sku.id.clone(),
        product_id: product.id,
        product_title: product.title,
        sku_code: sku.code,
        spec: sku.spec,
        price_cents: sku.price_cents,
        stock: sku.stock,
        quantity: row.quantity,
        selected: row.selected,
        available: merchant_active
            && product.status == "on_sale"
            && !product.deleted
            && sku.status == "active"
            && sku.stock >= row.quantity as i64,
    })
}

fn order_view(state: &State, id: &str) -> CommerceResult<OrderView> {
    state.orders.get(id).cloned().ok_or(CommerceError::NotFound)
}

fn add_event(
    order: &mut OrderView,
    event: &str,
    from: Option<&str>,
    to: Option<&str>,
    actor: Option<&str>,
    note: Option<&str>,
) {
    order.events.push(OrderEvent {
        id: id("evt"),
        order_id: order.order.id.clone(),
        event: event.into(),
        from_status: from.map(str::to_string),
        to_status: to.map(str::to_string),
        actor: actor.map(str::to_string),
        note: note.map(str::to_string),
        created_at_unix_ms: now_ms(),
    });
}

fn ledger_credit(
    state: &mut State,
    merchant_id: &str,
    tenant_id: Option<&str>,
    order_id: &str,
    kind: &str,
    amount: Money,
) {
    state.ledger.push(MerchantLedgerEntry {
        id: id("led"),
        merchant_id: merchant_id.into(),
        tenant_id: tenant_id.map(str::to_string),
        order_id: Some(order_id.into()),
        kind: kind.into(),
        amount_cents: amount,
        settled: false,
        settlement_id: None,
        created_at_unix_ms: now_ms(),
    });
}

mod merchant;
mod catalog;
mod ordering;
mod aftersale;
mod cart;
mod marketing;
mod membership;
mod review;
mod settlement;










impl CommerceStore for MemoryCommerceStore {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn seed_product(store: &MemoryCommerceStore) -> (String, String) {
        store.ensure_defaults().await.unwrap();
        let now = now_ms();
        let product = Product {
            id: "p1".into(),
            merchant_id: "default".into(),
            brand_id: None,
            freight_template_id: None,
            category_id: Some("default".into()),
            title: "Demo".into(),
            subtitle: None,
            description: None,
            images: Vec::new(),
            status: "on_sale".into(),
            sort: 0,
            sales: 0,
            tax_bps: 0,
            tenant_id: None,
            deleted: false,
            version: 0,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        let sku = Sku {
            id: "s1".into(),
            product_id: "p1".into(),
            merchant_id: "default".into(),
            code: "DEMO".into(),
            spec: json!({"color":"red"}),
            price_cents: 1000,
            compare_at_cents: None,
            cost_cents: None,
            stock: 10,
            reserved: 0,
            status: "active".into(),
            version: 0,
            created_at_unix_ms: now,
            updated_at_unix_ms: now,
        };
        store
            .upsert_product(product, vec![sku], "test")
            .await
            .unwrap();
        ("p1".into(), "s1".into())
    }

    #[tokio::test]
    async fn order_lifecycle_reserves_paid_ships_refunds() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co1".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 2,
                    }],
                    address: json!({"name":"A"}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap();
        assert_eq!(orders.len(), 1);
        let id = orders[0].order.id.clone();
        assert_eq!(orders[0].order.payable_cents, 2000);
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 8);
        assert_eq!(sku_now.reserved, 2);

        let paid = store
            .mark_paid(PaidOrder {
                order_id: id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 2000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        assert_eq!(paid.order.status, "paid");
        assert_eq!(store.merchant_balance("default", None).await.unwrap(), 2000);

        let shipped = store
            .ship_order(ShipOrder {
                order_id: id.clone(),
                carrier: "SF".into(),
                tracking_no: "T1".into(),
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        assert_eq!(shipped.order.status, "shipped");
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.reserved, 0);

        let refund = store
            .request_refund(RefundRequest {
                order_id: id.clone(),
                order_item_id: Some(shipped.items[0].id.clone()),
                amount_cents: 500,
                quantity: Some(1),
                reason: "damaged".into(),
                actor: Some("buyer".into()),
                buyer_id: Some("buyer".into()),
            })
            .await
            .unwrap();
        let decided = store
            .decide_refund(RefundDecision {
                refund_id: refund.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap();
        assert_eq!(decided.status, "completed");
        let after = store.get_order(&id).await.unwrap().unwrap();
        assert_eq!(after.order.refunded_cents, 500);
        assert_eq!(after.order.payment_status, "partially_refunded");
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 9);
    }

    #[tokio::test]
    async fn checkout_is_idempotent_per_buyer_and_tenant() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let request = |buyer: &str, tenant: Option<&str>| CheckoutRequest {
            checkout_no: "co-idem".into(),
            buyer_id: buyer.into(),
            items: vec![CheckoutLine {
                sku_id: sku.clone(),
                quantity: 1,
            }],
            address: json!({}),
            remark: None,
            tenant_id: tenant.map(str::to_string),
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: None,
        };
        let first = store
            .place_order(request("buyer", Some("t1")), None)
            .await
            .unwrap();
        let replay = store
            .place_order(request("buyer", Some("t1")), None)
            .await
            .unwrap();
        assert_eq!(first[0].order.id, replay[0].order.id);
        let other_buyer = store
            .place_order(request("buyer2", Some("t1")), None)
            .await
            .unwrap();
        assert_ne!(first[0].order.id, other_buyer[0].order.id);
        let other_tenant = store
            .place_order(request("buyer", Some("t2")), None)
            .await
            .unwrap();
        assert_ne!(first[0].order.id, other_tenant[0].order.id);
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 7);
    }

    #[tokio::test]
    async fn duplicate_lines_validate_aggregate_stock_without_mutation() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let err = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-stock".into(),
                    buyer_id: "buyer".into(),
                    items: vec![
                        CheckoutLine {
                            sku_id: sku.clone(),
                            quantity: 6,
                        },
                        CheckoutLine {
                            sku_id: sku,
                            quantity: 6,
                        },
                    ],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 10);
        assert_eq!(sku_now.reserved, 0);
        assert!(store
            .list_orders(OrderFilter::default())
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn multi_merchant_checkout_splits_orders() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_merchant(Merchant {
                id: "m2".into(),
                name: "M2".into(),
                status: "active".into(),
                contact_name: None,
                contact_phone: None,
                commission_bps: 100,
                currency: "CNY".into(),
                tenant_id: None,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            })
            .await
            .unwrap();
        store
            .upsert_product(
                Product {
                    id: "p2".into(),
                    merchant_id: "m2".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "Second".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 0,
                    tenant_id: None,
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s2".into(),
                    product_id: "p2".into(),
                    merchant_id: "m2".into(),
                    code: "SECOND".into(),
                    spec: json!({}),
                    price_cents: 300,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-split".into(),
                    buyer_id: "buyer".into(),
                    items: vec![
                        CheckoutLine {
                            sku_id: sku,
                            quantity: 1,
                        },
                        CheckoutLine {
                            sku_id: "s2".into(),
                            quantity: 2,
                        },
                    ],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(orders.len(), 2);
        let mut merchants: Vec<_> = orders.iter().map(|o| o.order.merchant_id.clone()).collect();
        merchants.sort();
        assert_eq!(merchants, vec!["default".to_string(), "m2".to_string()]);
        assert_eq!(
            orders.iter().map(|o| o.order.payable_cents).sum::<i64>(),
            1600
        );
    }

    #[tokio::test]
    async fn tenant_cannot_buy_another_tenants_product() {
        let store = MemoryCommerceStore::new();
        store.ensure_defaults().await.unwrap();
        let now = now_ms();
        store
            .upsert_product(
                Product {
                    id: "p-t2".into(),
                    merchant_id: "default".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "Tenant two".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 0,
                    tenant_id: Some("t2".into()),
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s-t2".into(),
                    product_id: "p-t2".into(),
                    merchant_id: "default".into(),
                    code: "T2".into(),
                    spec: json!({}),
                    price_cents: 100,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let err = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-tenant".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: "s-t2".into(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::NotFound));
    }

    #[tokio::test]
    async fn concurrent_pending_refunds_cannot_exceed_paid_amount() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-refund".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 2000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let refund_request = || RefundRequest {
            order_id: order.order.id.clone(),
            order_item_id: None,
            amount_cents: 1500,
            quantity: None,
            reason: "test".into(),
            actor: Some("ops".into()),
            buyer_id: None,
        };
        let first = store.request_refund(refund_request()).await.unwrap();
        let second = store.request_refund(refund_request()).await.unwrap();
        store
            .decide_refund(RefundDecision {
                refund_id: first.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap();
        let err = store
            .decide_refund(RefundDecision {
                refund_id: second.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
    }

    #[tokio::test]
    async fn merchant_ledger_and_settlement_are_tenant_scoped() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        for (tenant, checkout) in [("t1", "co-t1"), ("t2", "co-t2")] {
            let order = store
                .place_order(
                    CheckoutRequest {
                        checkout_no: checkout.into(),
                        buyer_id: "buyer".into(),
                        items: vec![CheckoutLine {
                            sku_id: sku.clone(),
                            quantity: 1,
                        }],
                        address: json!({}),
                        remark: None,
                        tenant_id: Some(tenant.into()),
                        coupon_claim_id: None,
                        points_to_use: 0,
                        promotion: None,
                    },
                    Some("default"),
                )
                .await
                .unwrap()
                .remove(0);
            store
                .mark_paid(PaidOrder {
                    order_id: order.order.id,
                    provider: "manual".into(),
                    channel: None,
                    external_no: None,
                    gateway_attempt_id: None,
                    amount_cents: 1000,
                    actor: Some("ops".into()),
                })
                .await
                .unwrap();
        }
        assert_eq!(
            store.merchant_balance("default", Some("t1")).await.unwrap(),
            1000
        );
        assert_eq!(
            store.merchant_balance("default", Some("t2")).await.unwrap(),
            1000
        );
        assert_eq!(store.merchant_balance("default", None).await.unwrap(), 2000);
        let settlement = store
            .settle_merchant("default", "2026-12-01", "2026-12-31", "ops", Some("t1"))
            .await
            .unwrap();
        assert_eq!(settlement.tenant_id.as_deref(), Some("t1"));
        assert_eq!(
            store.merchant_balance("default", Some("t1")).await.unwrap(),
            0
        );
        assert_eq!(
            store.merchant_balance("default", Some("t2")).await.unwrap(),
            1000
        );
        assert_eq!(
            store
                .list_settlements(None, Some("t2"))
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn return_requests_respect_remaining_quantity_and_decisions() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-return".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 2000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let item_id = order.items[0].id.clone();
        let ret = store
            .request_return("t1", "buyer", &item_id, 1, "broken")
            .await
            .unwrap();
        assert!(store
            .request_return("t1", "buyer", &item_id, 2, "too many")
            .await
            .is_err());
        let approved = store
            .decide_return(&ret.id, "approved", Some("ok"), None)
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert_eq!(
            store
                .list_returns(Some("t1"), Some("buyer"), Some("approved"))
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn review_and_invoice_require_completed_order_and_are_single_use() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-after".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap()
            .remove(0);
        let order_id = order.order.id.clone();
        let item_id = order.items[0].id.clone();
        store
            .mark_paid(PaidOrder {
                order_id: order_id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 1000,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let invoice = store
            .request_invoice("t1", "buyer", &order_id, "personal", "Buyer", None, None)
            .await
            .unwrap();
        assert!(store
            .request_invoice("t1", "buyer", &order_id, "personal", "Buyer", None, None)
            .await
            .is_err());
        let decided = store
            .decide_invoice(&invoice.id, "issued", Some("https://inv/1"), None)
            .await
            .unwrap();
        assert_eq!(decided.status, "issued");

        store
            .ship_order(ShipOrder {
                order_id: order_id.clone(),
                carrier: "SF".into(),
                tracking_no: "T1".into(),
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        store.deliver_order(&order_id, "ops").await.unwrap();
        let review = store
            .create_review("t1", "buyer", &item_id, 5, "great", vec![])
            .await
            .unwrap();
        assert!(store
            .create_review("t1", "buyer", &item_id, 4, "again", vec![])
            .await
            .is_err());
        let approved = store
            .moderate_review(&review.id, "approved", Some("thanks"))
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert_eq!(
            store
                .list_reviews(Some("t1"), Some("p1"), Some("approved"), 10, 0)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn flash_sale_price_quota_and_member_limit_are_enforced() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_flash_sale(
                FlashSale {
                    id: String::new(),
                    name: "Flash".into(),
                    starts_at_unix_ms: now.saturating_sub(1000),
                    ends_at_unix_ms: now + 86_400_000,
                    status: "active".into(),
                    tenant_id: None,
                    created_at_unix_ms: 0,
                    updated_at_unix_ms: 0,
                    items: Vec::new(),
                },
                vec![FlashSaleItem {
                    id: String::new(),
                    sale_id: String::new(),
                    sku_id: sku.clone(),
                    price_cents: 500,
                    quota: 2,
                    sold: 0,
                    limit_per_member: 1,
                }],
            )
            .await
            .unwrap();
        let checkout = |buyer: &str, no: &str| CheckoutRequest {
            checkout_no: no.into(),
            buyer_id: buyer.into(),
            items: vec![CheckoutLine {
                sku_id: sku.clone(),
                quantity: 1,
            }],
            address: json!({}),
            remark: None,
            tenant_id: None,
            coupon_claim_id: None,
            points_to_use: 0,
            promotion: None,
        };
        let first = store
            .place_order(checkout("b1", "co-f1"), None)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(first.order.payable_cents, 500);
        assert!(first.items[0].flash_sale_id.is_some());
        assert!(store
            .place_order(checkout("b1", "co-f2"), None)
            .await
            .is_err());
        let second = store
            .place_order(checkout("b2", "co-f3"), None)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(second.order.payable_cents, 500);
        let third = store
            .place_order(checkout("b3", "co-f4"), None)
            .await
            .unwrap()
            .remove(0);
        assert_eq!(third.order.payable_cents, 1000);
        assert!(third.items[0].flash_sale_id.is_none());
    }

    #[tokio::test]
    async fn full_reduction_applies_per_merchant_threshold() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_full_reduction(FullReduction {
                id: String::new(),
                name: "Save 2".into(),
                threshold_cents: 1000,
                discount_cents: 200,
                currency: "CNY".into(),
                starts_at_unix_ms: now.saturating_sub(1000),
                ends_at_unix_ms: now + 86_400_000,
                status: "active".into(),
                tenant_id: None,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-full".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        assert_eq!(order.order.discount_cents, 200);
        assert_eq!(order.order.payable_cents, 1800);
    }

    #[tokio::test]
    async fn coupon_claim_applies_discount_and_is_consumed() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        let coupon = store
            .upsert_coupon(Coupon {
                id: String::new(),
                code: "SAVE5".into(),
                name: "Save 5".into(),
                kind: "fixed".into(),
                value: 500,
                min_spend_cents: 1000,
                max_discount_cents: None,
                starts_at_unix_ms: now.saturating_sub(1000),
                ends_at_unix_ms: now + 86_400_000,
                total_quota: 10,
                per_member_limit: 1,
                used_count: 0,
                status: "active".into(),
                currency: "CNY".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let claim = store.claim_coupon("t1", "buyer", "save5").await.unwrap();
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-coupon".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: Some(claim.claim.id.clone()),
                    points_to_use: 0,
                    promotion: None,
                },
                Some("default"),
            )
            .await
            .unwrap();
        assert_eq!(orders[0].order.discount_cents, 500);
        assert_eq!(orders[0].order.payable_cents, 1500);
        let claims = store.list_member_coupons("t1", "buyer").await.unwrap();
        assert_eq!(claims[0].claim.status, "used");
        assert!(store.claim_coupon("t1", "buyer", "SAVE5").await.is_err());
        let _ = coupon;
    }

    #[tokio::test]
    async fn member_level_discount_points_and_growth_close_the_loop() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_member_level(MemberLevel {
                id: String::new(),
                name: "Silver".into(),
                min_growth: 0,
                discount_bps: 1000,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let signin = store.sign_in("t1", "buyer").await.unwrap();
        assert!(signin.points_awarded > 0);
        assert!(store.sign_in("t1", "buyer").await.is_err());
        let account = store.member_account("t1", "buyer").await.unwrap();
        assert_eq!(account.level.as_ref().unwrap().name, "Silver");
        let points = account.account.points;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-club".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: points,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        assert_eq!(order.order.member_discount_cents, 100);
        assert_eq!(order.order.points_discount_cents, points);
        assert_eq!(order.order.payable_cents, 900 - points);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 900 - points,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let after = store.member_account("t1", "buyer").await.unwrap();
        assert_eq!(after.account.growth, (900 - points) / 100);
        assert_eq!(after.account.points, (900 - points) / 100);
        let _ = now;
    }

    #[tokio::test]
    async fn merchant_currency_and_tax_flow_into_order_totals() {
        let store = MemoryCommerceStore::new();
        store.ensure_defaults().await.unwrap();
        let now = now_ms();
        store
            .upsert_merchant(Merchant {
                id: "usd".into(),
                name: "USD".into(),
                status: "active".into(),
                contact_name: None,
                contact_phone: None,
                commission_bps: 0,
                currency: "USD".into(),
                tenant_id: None,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            })
            .await
            .unwrap();
        store
            .upsert_product(
                Product {
                    id: "p-usd".into(),
                    merchant_id: "usd".into(),
                    brand_id: None,
                    freight_template_id: None,
                    category_id: None,
                    title: "USD".into(),
                    subtitle: None,
                    description: None,
                    images: Vec::new(),
                    status: "on_sale".into(),
                    sort: 0,
                    sales: 0,
                    tax_bps: 1000,
                    tenant_id: None,
                    deleted: false,
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                },
                vec![Sku {
                    id: "s-usd".into(),
                    product_id: "p-usd".into(),
                    merchant_id: "usd".into(),
                    code: "USD".into(),
                    spec: json!({}),
                    price_cents: 1000,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 5,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now,
                    updated_at_unix_ms: now,
                }],
                "test",
            )
            .await
            .unwrap();
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-usd".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: "s-usd".into(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        assert_eq!(order.order.total_cents, 1000);
        assert_eq!(order.order.tax_cents, 100);
        assert_eq!(order.order.payable_cents, 1100);
        assert_eq!(order.order.currency, "USD");
        assert_eq!(order.items[0].tax_cents, 100);
        store
            .mark_paid(PaidOrder {
                order_id: order.order.id,
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: 1100,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        assert_eq!(store.merchant_balance("usd", None).await.unwrap(), 1100);
    }

    #[tokio::test]
    async fn cart_upserts_selection_and_clears_checked_out_lines() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let item = store
            .upsert_cart_item("t1", "buyer", &sku, 2)
            .await
            .unwrap();
        assert_eq!(item.quantity, 2);
        assert!(item.available);
        assert_eq!(store.list_cart("t1", "buyer").await.unwrap().len(), 1);
        assert!(store.list_cart("t2", "buyer").await.unwrap().is_empty());
        store
            .set_cart_selected("t1", "buyer", &sku, false)
            .await
            .unwrap();
        assert!(!store.list_cart("t1", "buyer").await.unwrap()[0].selected);
        store
            .set_cart_selected("t1", "buyer", &sku, true)
            .await
            .unwrap();
        let orders = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-cart".into(),
                    buyer_id: "buyer".into(),
                    items: store
                        .list_cart("t1", "buyer")
                        .await
                        .unwrap()
                        .into_iter()
                        .filter(|item| item.selected)
                        .map(|item| CheckoutLine {
                            sku_id: item.sku_id,
                            quantity: item.quantity,
                        })
                        .collect(),
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(orders[0].order.payable_cents, 2000);
        store.clear_selected_cart("t1", "buyer").await.unwrap();
        assert!(store.list_cart("t1", "buyer").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn pending_orders_expire_and_release_stock() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-expire".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .remove(0);
        let expired = store
            .expire_pending_orders(order.order.created_at_unix_ms + 1)
            .await
            .unwrap();
        assert_eq!(expired, 1);
        let after = store.get_order(&order.order.id).await.unwrap().unwrap();
        assert_eq!(after.order.status, "cancelled");
        let sku_now = store.get_product("p1").await.unwrap().unwrap().skus[0].clone();
        assert_eq!(sku_now.stock, 10);
        assert_eq!(sku_now.reserved, 0);
    }

    #[tokio::test]
    async fn list_filters_paginate_and_count() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        for buyer in ["a", "b", "c"] {
            store
                .place_order(
                    CheckoutRequest {
                        checkout_no: format!("co-{buyer}"),
                        buyer_id: buyer.into(),
                        items: vec![CheckoutLine {
                            sku_id: sku.clone(),
                            quantity: 1,
                        }],
                        address: json!({}),
                        remark: None,
                        tenant_id: None,
                        coupon_claim_id: None,
                        points_to_use: 0,
                        promotion: None,
                    },
                    None,
                )
                .await
                .unwrap();
        }
        let filter = OrderFilter {
            limit: Some(2),
            offset: Some(1),
            ..OrderFilter::default()
        };
        assert_eq!(store.count_orders(&filter).await.unwrap(), 3);
        let page = store.list_orders(filter).await.unwrap();
        assert_eq!(page.len(), 2);

        let products = ProductFilter {
            limit: Some(1),
            offset: Some(0),
            ..ProductFilter::default()
        };
        assert_eq!(store.count_products(&products).await.unwrap(), 1);
        assert_eq!(store.list_products(products).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn product_save_cannot_remove_reserved_sku() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co-remove".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap();
        let current = store.get_product("p1").await.unwrap().unwrap();
        let product = current.product;
        let err = store
            .upsert_product(
                product,
                vec![Sku {
                    id: "s-new".into(),
                    product_id: "p1".into(),
                    merchant_id: "default".into(),
                    code: "NEW".into(),
                    spec: json!({}),
                    price_cents: 100,
                    compare_at_cents: None,
                    cost_cents: None,
                    stock: 1,
                    reserved: 0,
                    status: "active".into(),
                    version: 0,
                    created_at_unix_ms: now_ms(),
                    updated_at_unix_ms: now_ms(),
                }],
                "test",
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
    }

    #[tokio::test]
    async fn single_mode_rejects_foreign_merchant() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let now = now_ms();
        store
            .upsert_merchant(Merchant {
                id: "m2".into(),
                name: "M2".into(),
                status: "active".into(),
                contact_name: None,
                contact_phone: None,
                commission_bps: 100,
                currency: "CNY".into(),
                tenant_id: None,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            })
            .await
            .unwrap();
        let err = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "co2".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku,
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                Some("m2"),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Forbidden(_)));
    }

    #[tokio::test]
    async fn group_activity_reaches_success_and_claims_once() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let activity = store
            .upsert_group_activity(GroupActivity {
                id: String::new(),
                name: "Group".into(),
                sku_id: sku.clone(),
                group_price_cents: 800,
                required_members: 2,
                limit_per_member: 1,
                duration_hours: 24,
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let record = store.start_group("t1", "a", &activity.id).await.unwrap();
        assert_eq!(record.record.status, "in_progress");
        assert_eq!(record.members.len(), 1);
        assert!(store.start_group("t1", "a", &activity.id).await.is_err());
        assert!(store.start_group("t2", "a", &activity.id).await.is_err());
        let record = store
            .join_group("t1", "b", &record.record.id)
            .await
            .unwrap();
        assert_eq!(record.record.status, "success");
        assert_eq!(record.record.user_count, 2);

        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "group-1".into(),
                    buyer_id: "a".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: Some(CheckoutPromotion {
                        kind: "group".into(),
                        source_id: activity.id.clone(),
                        sku_id: sku.clone(),
                        unit_price_cents: activity.group_price_cents,
                        free_shipping: true,
                    }),
                },
                None,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        assert_eq!(order.order.payable_cents, 800);
        let view = store
            .claim_group_order(&record.record.id, "a", &order.order.id)
            .await
            .unwrap();
        assert_eq!(
            view.members[0].order_id.as_deref(),
            Some(order.order.id.as_str())
        );
        let retry = store
            .claim_group_order(&record.record.id, "a", &order.order.id)
            .await
            .unwrap();
        assert_eq!(retry.record.id, record.record.id);
        assert!(store
            .claim_group_order(&record.record.id, "c", &order.order.id)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn bargain_help_reduces_to_floor_once_per_helper() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let activity = store
            .upsert_bargain_activity(BargainActivity {
                id: String::new(),
                name: "Bargain".into(),
                sku_id: sku,
                first_price_cents: 300,
                floor_price_cents: 100,
                min_reduce_cents: 100,
                max_reduce_cents: 100,
                help_max_count: 3,
                duration_hours: 24,
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        let record = store.start_bargain("t1", "a", &activity.id).await.unwrap();
        assert_eq!(record.record.current_price_cents, 300);
        assert!(store
            .help_bargain("t1", "a", &record.record.id)
            .await
            .is_err());
        let record = store
            .help_bargain("t1", "b", &record.record.id)
            .await
            .unwrap();
        assert_eq!(record.record.current_price_cents, 200);
        assert_eq!(record.record.help_count, 1);
        let record = store
            .help_bargain("t1", "c", &record.record.id)
            .await
            .unwrap();
        assert_eq!(record.record.current_price_cents, 100);
        assert_eq!(record.record.status, "success");
        assert!(store
            .help_bargain("t1", "d", &record.record.id)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn points_redemption_deducts_points_and_is_limited() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let activity = store
            .upsert_points_activity(PointsActivity {
                id: String::new(),
                name: "Points".into(),
                sku_id: sku,
                points_cost: 100,
                stock: 2,
                total_stock: 2,
                per_member_limit: 1,
                status: "active".into(),
                tenant_id: Some("t1".into()),
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            })
            .await
            .unwrap();
        store.sign_in("t1", "a").await.unwrap();
        {
            let state_handle = store.scope_state();
            let mut state = state_handle.lock().unwrap();
            state
                .member_accounts
                .get_mut(&("t1".to_string(), "a".to_string()))
                .unwrap()
                .points = 150;
        }
        let order = store
            .redeem_points("t1", "a", &activity.id, "pts-1", json!({}), None)
            .await
            .unwrap();
        assert_eq!(order.order.payable_cents, 0);
        assert_eq!(order.order.status, "paid");
        let account = store.member_account("t1", "a").await.unwrap();
        assert_eq!(account.account.points, 50);
        let activity_now = store
            .list_points_activities()
            .await
            .unwrap()
            .into_iter()
            .find(|row| row.id == activity.id)
            .unwrap();
        assert_eq!(activity_now.stock, 1);
        let retry = store
            .redeem_points("t1", "a", &activity.id, "pts-1", json!({}), None)
            .await
            .unwrap();
        assert_eq!(retry.order.id, order.order.id);
        let account = store.member_account("t1", "a").await.unwrap();
        assert_eq!(account.account.points, 50);
        let existing = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "collide".into(),
                    buyer_id: "b".into(),
                    items: vec![CheckoutLine {
                        sku_id: activity.sku_id.clone(),
                        quantity: 1,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: Some("t1".into()),
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        store.sign_in("t1", "b").await.unwrap();
        {
            let state_handle = store.scope_state();
            let mut state = state_handle.lock().unwrap();
            state
                .member_accounts
                .get_mut(&("t1".to_string(), "b".to_string()))
                .unwrap()
                .points = 150;
        }
        let err = store
            .redeem_points("t1", "b", &activity.id, "collide", json!({}), None)
            .await
            .unwrap_err();
        assert!(matches!(err, CommerceError::Conflict(_)));
        assert_eq!(
            store
                .get_order(&existing.order.id)
                .await
                .unwrap()
                .unwrap()
                .order
                .status,
            "pending_payment"
        );
        let account = store.member_account("t1", "b").await.unwrap();
        assert_eq!(account.account.points, 150);
        assert!(store
            .redeem_points("t1", "a", &activity.id, "pts-2", json!({}), None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn full_amount_refund_without_item_restocks_and_cancels() {
        let store = MemoryCommerceStore::new();
        let (_product, sku) = seed_product(&store).await;
        let order = store
            .place_order(
                CheckoutRequest {
                    checkout_no: "refund-all".into(),
                    buyer_id: "buyer".into(),
                    items: vec![CheckoutLine {
                        sku_id: sku.clone(),
                        quantity: 2,
                    }],
                    address: json!({}),
                    remark: None,
                    tenant_id: None,
                    coupon_claim_id: None,
                    points_to_use: 0,
                    promotion: None,
                },
                None,
            )
            .await
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let paid = store
            .mark_paid(PaidOrder {
                order_id: order.order.id.clone(),
                provider: "manual".into(),
                channel: None,
                external_no: None,
                gateway_attempt_id: None,
                amount_cents: order.order.payable_cents,
                actor: Some("ops".into()),
            })
            .await
            .unwrap();
        let refund = store
            .request_refund(RefundRequest {
                order_id: paid.order.id.clone(),
                order_item_id: None,
                amount_cents: paid.order.paid_cents,
                quantity: None,
                reason: "full refund".into(),
                actor: Some("ops".into()),
                buyer_id: None,
            })
            .await
            .unwrap();
        let decided = store
            .decide_refund(RefundDecision {
                refund_id: refund.id,
                approve: true,
                operator: "ops".into(),
                note: None,
            })
            .await
            .unwrap();
        assert_eq!(decided.status, "completed");
        let after = store.get_order(&paid.order.id).await.unwrap().unwrap();
        assert_eq!(after.order.status, "cancelled");
        assert_eq!(after.order.payment_status, "refunded");
        assert!(after
            .items
            .iter()
            .all(|item| item.refunded_quantity == item.quantity));
        let product = store.get_product("p1").await.unwrap().unwrap();
        assert_eq!(product.skus[0].stock, 10);
        assert_eq!(product.skus[0].reserved, 0);
    }
}
