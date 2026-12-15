use forge_module_mall::commerce::{CatalogStore, MerchantStore, OrderingStore};
use forge_module_mall::{
    CheckoutLine, CheckoutRequest, MemoryCommerceStore, PaidOrder, Product, Sku,
};
use serde_json::json;

async fn store_with_order() -> (MemoryCommerceStore, String) {
    let store = MemoryCommerceStore::new();
    store.ensure_defaults().await.unwrap();
    let now = 1_700_000_000_000u64;
    store
        .upsert_product(
            Product {
                id: "p1".into(),
                merchant_id: "default".into(),
                brand_id: None,
                freight_template_id: None,
                category_id: None,
                title: "Demo".into(),
                subtitle: None,
                description: None,
                images: Vec::new(),
                status: "on_sale".into(),
                sort: 0,
                sales: 0,
                tax_bps: 0,
                tenant_id: Some("t1".into()),
                deleted: false,
                version: 0,
                created_at_unix_ms: now,
                updated_at_unix_ms: now,
            },
            vec![Sku {
                id: "s1".into(),
                product_id: "p1".into(),
                merchant_id: "default".into(),
                code: "DEMO".into(),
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
                checkout_no: "co-outbox".into(),
                buyer_id: "buyer".into(),
                items: vec![CheckoutLine {
                    sku_id: "s1".into(),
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
    (store, order.order.id)
}

#[tokio::test]
async fn mark_paid_stages_one_settled_event_with_tenant() {
    let (store, order_id) = store_with_order().await;
    store
        .mark_paid(PaidOrder {
            order_id: order_id.clone(),
            provider: "test".into(),
            channel: None,
            external_no: Some("ext-1".into()),
            gateway_attempt_id: Some("attempt-1".into()),
            amount_cents: 1000,
            actor: None,
        })
        .await
        .unwrap();

    let events = store.outbox_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, "commerce.order.settled");
    assert_eq!(
        events[0].tenant.as_tenant_id().map(|t| t.as_str()),
        Some("t1")
    );
    assert!(events[0].payload.get("tenant_id").is_none());
    assert_eq!(events[0].payload["order_id"], order_id);
    assert_eq!(events[0].payload["lines"][0]["sku_id"], "s1");
}
