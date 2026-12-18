//! Tenant isolation on the mall admin surface.
//!
//! A tenant operator sees exactly the rows stamped with its own tenant; a
//! `NULL` `tenant_id` (platform) row is reachable only by the wildcard platform
//! operator. `NULL` must never mean "visible to every tenant".

mod support;

use axum::http::StatusCode;
use support::*;

#[tokio::test]
async fn foreign_tenant_order_is_neither_readable_nor_listed() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-order", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-tenant-2",
        Some("t2"),
        "buyer-t2",
        "sku-order",
        1,
        Some("pay_t2"),
    )
    .await;

    let t1 = tenant_operator("t1");
    let (status, body) = harness
        .send(request(
            "GET",
            &format!("/admin/mall/orders/{order_id}"),
            &t1,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "foreign order leaked: {body}"
    );

    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/orders",
            &t1,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        ids(&body).is_empty(),
        "tenant list must not include another tenant's orders: {body}"
    );

    let t2 = tenant_operator("t2");
    let (status, body) = harness
        .send(request(
            "GET",
            &format!("/admin/mall/orders/{order_id}"),
            &t2,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "own order must stay readable: {body}"
    );
    assert_eq!(body["data"]["id"], order_id.as_str());

    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/orders",
            &platform_operator(),
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ids(&body),
        vec![order_id],
        "platform operator sees every tenant: {body}"
    );
}

#[tokio::test]
async fn null_tenant_order_is_visible_only_to_the_platform_operator() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-global", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-global",
        None,
        "buyer-global",
        "sku-global",
        1,
        Some("pay_global"),
    )
    .await;

    let t1 = tenant_operator("t1");
    let (status, body) = harness
        .send(request(
            "GET",
            &format!("/admin/mall/orders/{order_id}"),
            &t1,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a NULL tenant row must not be visible to a tenant operator: {body}"
    );

    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/orders",
            &platform_operator(),
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        ids(&body),
        vec![order_id],
        "platform operator keeps platform-wide reads: {body}"
    );
}

#[tokio::test]
async fn merchant_list_scopes_tenants_and_hides_platform_rows() {
    let harness = Harness::tenant_scoped();
    tenant_merchant(&harness.store, "m-t1", "t1").await;
    tenant_merchant(&harness.store, "m-t2", "t2").await;
    global_merchant(&harness.store, "m-global").await;

    let t1 = tenant_operator("t1");
    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/merchants",
            &t1,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), vec!["m-t1".to_string()], "{body}");

    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/merchants",
            &platform_operator(),
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut all = ids(&body);
    all.sort();
    assert_eq!(
        all,
        vec![
            "m-global".to_string(),
            "m-t1".to_string(),
            "m-t2".to_string()
        ],
        "{body}"
    );

    let (status, _) = harness
        .send(request(
            "GET",
            "/admin/mall/merchants/m-global/balance",
            &t1,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "platform merchant balance must not be readable by a tenant"
    );
}

#[tokio::test]
async fn platform_coupons_are_not_listed_for_a_tenant_operator() {
    let harness = Harness::tenant_scoped();
    global_coupon(&harness.store, "coupon-global").await;

    let t1 = tenant_operator("t1");
    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/coupons",
            &t1,
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        ids(&body).is_empty(),
        "global coupons are platform rows: {body}"
    );

    let (status, body) = harness
        .send(request(
            "GET",
            "/admin/mall/coupons",
            &platform_operator(),
            serde_json::json!({}),
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), vec!["coupon-global".to_string()], "{body}");
}

#[tokio::test]
async fn tenant_writes_stamp_their_own_tenant_and_reject_foreign_rows() {
    let harness = Harness::tenant_scoped();
    tenant_merchant(&harness.store, "m-t2", "t2").await;

    let t1 = tenant_operator("t1");
    let (status, body) = harness
        .send(request(
            "POST",
            "/admin/mall/merchants",
            &t1,
            serde_json::json!({ "name": "shop" }),
        ))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let created = harness
        .store
        .get_merchant(body["data"]["id"].as_str().expect("id"))
        .await
        .expect("merchant")
        .expect("merchant exists");
    assert_eq!(
        created.tenant_id.as_deref(),
        Some("t1"),
        "a tenant write must never persist a NULL tenant"
    );

    let (status, body) = harness
        .send(request(
            "POST",
            "/admin/mall/merchants",
            &t1,
            serde_json::json!({ "id": "m-t2", "name": "hijack" }),
        ))
        .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "writing another tenant's row must fail closed: {body}"
    );
    let foreign = harness
        .store
        .get_merchant("m-t2")
        .await
        .expect("merchant")
        .expect("merchant exists");
    assert_eq!(foreign.name, "m-t2", "foreign row must stay untouched");
}

#[tokio::test]
async fn operator_without_a_tenant_claim_cannot_write_in_a_tenant_scope() {
    let harness = Harness::tenant_scoped();
    let before = harness
        .store
        .list_merchants()
        .await
        .expect("merchants")
        .len();

    let (status, body) = harness
        .send(request(
            "POST",
            "/admin/mall/merchants",
            &operator_without_tenant_claim(),
            serde_json::json!({ "name": "orphan" }),
        ))
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a missing tenant claim must not fall back to a platform row: {body}"
    );
    assert_eq!(
        harness
            .store
            .list_merchants()
            .await
            .expect("merchants")
            .len(),
        before,
        "a rejected write must not persist"
    );
}
