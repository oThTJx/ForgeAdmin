//! Cross-backend contract tests for the commerce store.
//!
//! Every scenario runs against `MemoryCommerceStore` and, when
//! `FORGE_TEST_DATABASE_URL` is set, against `PgCommerceStore`.
//! A behavior that only one backend satisfies is a defect (STANDARDS §2.7, I4).

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use forge_module_mall::{
    CheckoutLine, CheckoutRequest, CommerceStore, MemoryCommerceStore, PaidOrder, Product,
    RefundDecision, RefundRequest, ShipOrder, Sku,
};
use serde_json::json;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn backends() -> Vec<(&'static str, Arc<dyn CommerceStore>)> {
    #[allow(unused_mut)]
    let mut out: Vec<(&'static str, Arc<dyn CommerceStore>)> =
        vec![("memory", Arc::new(MemoryCommerceStore::new()))];
    #[cfg(feature = "postgres")]
    if let Some(url) = test_pg_url() {
        out.push(("postgres", Arc::new(connect_and_seed(&url).await)));
    }
    out
}

async fn seed_product(store: &dyn CommerceStore, tag: &str) -> (String, String) {
    store.ensure_defaults().await.unwrap();
    let now = now_ms();
    let product_id = format!("{tag}-p");
    let sku_id = format!("{tag}-s");
    store
        .upsert_product(
            Product {
                id: product_id.clone(),
                merchant_id: "default".into(),
                brand_id: None,
                freight_template_id: None,
                category_id: Some("default".into()),
                title: format!("{tag} product"),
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
                id: sku_id.clone(),
                product_id,
                merchant_id: "default".into(),
                code: format!("{tag}-SKU"),
                spec: json!({"color": "red"}),
                price_cents: 1000,
                compare_at_cents: None,
                cost_cents: None,
                stock: 10,
                reserved: 0,
                status: "active".into(),
                version: 0,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            }],
            "contract",
        )
        .await
        .unwrap();
    (format!("{tag}-p"), sku_id)
}

async fn place(store: &dyn CommerceStore, tag: &str, sku: &str, quantity: i32) -> String {
    let orders = store
        .place_order(
            CheckoutRequest {
                checkout_no: format!("{tag}-co"),
                buyer_id: "buyer".into(),
                items: vec![CheckoutLine {
                    sku_id: sku.into(),
                    quantity,
                }],
                address: json!({"name": "A"}),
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
    assert_eq!(orders.len(), 1, "one order per merchant");
    orders[0].order.id.clone()
}

async fn sku_state(store: &dyn CommerceStore, product: &str) -> (i64, i64) {
    let product = store.get_product(product).await.unwrap().unwrap();
    (product.skus[0].stock, product.skus[0].reserved)
}

/// Full lifecycle must conserve stock and money identically on every backend.
async fn order_lifecycle(store: &dyn CommerceStore, backend: &str) {
    let tag = format!("{backend}-life");
    let (product, sku) = seed_product(store, &tag).await;
    let order_id = place(store, &tag, &sku, 2).await;

    assert_eq!(
        sku_state(store, &product).await,
        (8, 2),
        "{backend}: reserve"
    );
    let order = store.get_order(&order_id).await.unwrap().unwrap();
    assert_eq!(order.order.payable_cents, 2000, "{backend}: payable");

    let paid = store
        .mark_paid(PaidOrder {
            order_id: order_id.clone(),
            provider: "manual".into(),
            channel: None,
            external_no: None,
            gateway_attempt_id: None,
            amount_cents: 2000,
            actor: Some("ops".into()),
        })
        .await
        .unwrap();
    assert_eq!(paid.order.status, "paid", "{backend}: paid");
    assert_eq!(
        store.merchant_balance("default", None).await.unwrap(),
        2000,
        "{backend}: merchant balance"
    );

    let shipped = store
        .ship_order(ShipOrder {
            order_id: order_id.clone(),
            carrier: "SF".into(),
            tracking_no: format!("{tag}-T1"),
            actor: Some("ops".into()),
        })
        .await
        .unwrap();
    assert_eq!(shipped.order.status, "shipped", "{backend}: shipped");
    assert_eq!(
        sku_state(store, &product).await,
        (8, 0),
        "{backend}: release reserve"
    );

    let refund = store
        .request_refund(RefundRequest {
            order_id: order_id.clone(),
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
    assert_eq!(decided.status, "completed", "{backend}: refund completed");
    let after = store.get_order(&order_id).await.unwrap().unwrap();
    assert_eq!(after.order.refunded_cents, 500, "{backend}: refunded");
    assert_eq!(
        after.order.payment_status, "partially_refunded",
        "{backend}: payment status"
    );
    assert_eq!(
        sku_state(store, &product).await,
        (9, 0),
        "{backend}: restock"
    );
}

/// Cancelling an unpaid order must return reservation to available stock.
async fn cancel_releases_reservation(store: &dyn CommerceStore, backend: &str) {
    let tag = format!("{backend}-cancel");
    let (product, sku) = seed_product(store, &tag).await;
    let order_id = place(store, &tag, &sku, 2).await;
    assert_eq!(
        sku_state(store, &product).await,
        (8, 2),
        "{backend}: reserve"
    );

    let balance_before = store.merchant_balance("default", None).await.unwrap();
    let cancelled = store
        .cancel_order(&order_id, "ops", Some("changed mind"))
        .await
        .unwrap();
    assert_eq!(cancelled.order.status, "cancelled", "{backend}: cancelled");
    assert_eq!(
        sku_state(store, &product).await,
        (10, 0),
        "{backend}: released"
    );
    assert_eq!(
        store.merchant_balance("default", None).await.unwrap(),
        balance_before,
        "{backend}: no money moved"
    );
}

/// Expiring pending orders must cancel and release stock.
async fn pending_expiry(store: &dyn CommerceStore, backend: &str) {
    let tag = format!("{backend}-expire");
    let (product, sku) = seed_product(store, &tag).await;
    let order_id = place(store, &tag, &sku, 2).await;
    let created = store
        .get_order(&order_id)
        .await
        .unwrap()
        .unwrap()
        .order
        .created_at_unix_ms;

    let expired = store.expire_pending_orders(created + 1).await.unwrap();
    assert_eq!(expired, 1, "{backend}: expired count");
    let after = store.get_order(&order_id).await.unwrap().unwrap();
    assert_eq!(after.order.status, "cancelled", "{backend}: expiry status");
    assert_eq!(
        sku_state(store, &product).await,
        (10, 0),
        "{backend}: expiry stock"
    );
}

#[tokio::test]
async fn commerce_store_contract() {
    for (backend, store) in backends().await {
        let store = store.as_ref();
        order_lifecycle(store, backend).await;
        cancel_releases_reservation(store, backend).await;
        pending_expiry(store, backend).await;
    }
}

#[cfg(feature = "postgres")]
fn test_pg_url() -> Option<String> {
    match std::env::var("FORGE_TEST_DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
                "FORGE_REQUIRE_PG_TESTS=1 but FORGE_TEST_DATABASE_URL is unset"
            );
            None
        }
    }
}

#[cfg(feature = "postgres")]
async fn connect_and_seed(url: &str) -> forge_module_mall::PgCommerceStore {
    let db = forge_data_postgres::PgDatabase::connect(url)
        .await
        .expect("connect FORGE_TEST_DATABASE_URL");
    for fragment in forge_module_mall::migration_fragments() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(fragment.up_sql))
            .execute(db.pool())
            .await
            .unwrap_or_else(|error| panic!("migrate {}: {error}", fragment.name));
    }
    sqlx::raw_sql(
        "TRUNCATE public.mall_refund, public.mall_shipment, public.mall_order, public.mall_sku, \
         public.mall_product, public.mall_merchant_ledger, public.mall_order_item CASCADE",
    )
    .execute(db.pool())
    .await
    .expect("truncate commerce tables");
    forge_module_mall::PgCommerceStore::new(db)
}
