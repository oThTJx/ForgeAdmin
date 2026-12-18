//! Refund execution protocol on the mall admin surface.
//!
//! Ordering: the refund is durable in `pending`, the gateway is called only
//! after it is confirmed executable, and the local decision (`completed`) is
//! persisted only after the gateway accepts. A missing gateway attempt or a
//! gateway failure never leaves a local state that claims the money moved.

mod support;

use axum::http::StatusCode;
use support::*;

#[tokio::test]
async fn refund_without_a_gateway_attempt_is_rejected_and_stays_pending() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-manual", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-manual",
        Some("t1"),
        "buyer-t1",
        "sku-manual",
        1,
        None,
    )
    .await;

    let t1 = tenant_operator("t1");
    let refund = stage_refund(&harness, &t1, &order_id, 500).await;
    let (status, body) = decide(&harness, &t1, &refund.id).await;

    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a refund with no gateway attempt must not silently succeed: {body}"
    );
    assert!(
        harness.gateway.calls().is_empty(),
        "no gateway call may happen without an attempt id"
    );
    assert_eq!(
        refund_status(&harness.store, &refund.id).await,
        "pending",
        "the refund stays retryable"
    );
    let (paid, refunded, _) = order_amounts(&harness.store, &order_id).await;
    assert_eq!((paid, refunded), (1000, 0), "no money may be booked");
}

#[tokio::test]
async fn gateway_failure_keeps_the_refund_pending_and_books_nothing() {
    let harness = Harness::tenant_scoped_with_declining_gateway();
    seed_product(&harness.store, "sku-decline", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-decline",
        Some("t1"),
        "buyer-t1",
        "sku-decline",
        1,
        Some("pay_decline"),
    )
    .await;
    let balance_before = merchant_balance(&harness.store, "t1").await;

    let t1 = tenant_operator("t1");
    let refund = stage_refund(&harness, &t1, &order_id, 500).await;
    let (status, body) = decide(&harness, &t1, &refund.id).await;

    assert_eq!(
        status,
        StatusCode::BAD_GATEWAY,
        "a declined gateway must surface as an error: {body}"
    );
    let calls = harness.gateway.calls();
    assert_eq!(calls.len(), 1, "the gateway is called exactly once");
    assert_eq!(
        calls[0].local_status, "pending",
        "the gateway runs on the durable pending row, before the local decision"
    );
    assert_eq!(calls[0].attempt_id, "pay_decline");
    assert_eq!(calls[0].idempotency_key, refund.id);
    assert_eq!(
        refund_status(&harness.store, &refund.id).await,
        "pending",
        "a failed gateway leaves the refund retryable, never completed"
    );
    let (paid, refunded, payment_status) = order_amounts(&harness.store, &order_id).await;
    assert_eq!((paid, refunded), (1000, 0), "no money may be booked");
    assert_eq!(payment_status, "paid");
    assert_eq!(
        merchant_balance(&harness.store, "t1").await,
        balance_before,
        "a failed gateway must not move the merchant ledger"
    );
}

#[tokio::test]
async fn accepted_gateway_refund_completes_the_local_decision() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-ok", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-ok",
        Some("t1"),
        "buyer-t1",
        "sku-ok",
        1,
        Some("pay_ok"),
    )
    .await;

    let t1 = tenant_operator("t1");
    let refund = stage_refund(&harness, &t1, &order_id, 500).await;
    let (status, body) = decide(&harness, &t1, &refund.id).await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["data"]["status"], "completed");
    let calls = harness.gateway.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].tenant_id, "t1");
    assert_eq!(calls[0].attempt_id, "pay_ok");
    assert_eq!(calls[0].amount_cents, 500);
    assert_eq!(calls[0].idempotency_key, refund.id);
    assert_eq!(calls[0].local_status, "pending");
    assert_eq!(refund_status(&harness.store, &refund.id).await, "completed");
    let (paid, refunded, payment_status) = order_amounts(&harness.store, &order_id).await;
    assert_eq!(
        (paid, refunded),
        (1000, 500),
        "money is booked after the gateway"
    );
    assert_eq!(payment_status, "partially_refunded");
}

#[tokio::test]
async fn a_decided_refund_is_never_sent_to_the_gateway_twice() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-twice", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-twice",
        Some("t1"),
        "buyer-t1",
        "sku-twice",
        1,
        Some("pay_twice"),
    )
    .await;

    let t1 = tenant_operator("t1");
    let refund = stage_refund(&harness, &t1, &order_id, 400).await;
    let (status, _) = decide(&harness, &t1, &refund.id).await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = decide(&harness, &t1, &refund.id).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        harness.gateway.calls().len(),
        1,
        "a second decision must not refund again"
    );
}

#[tokio::test]
async fn a_refund_over_the_remaining_amount_is_refused_before_the_gateway() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-limit", 1000).await;
    let order_id = paid_order(
        &harness.store,
        "co-limit",
        Some("t1"),
        "buyer-t1",
        "sku-limit",
        1,
        Some("pay_limit"),
    )
    .await;

    let t1 = tenant_operator("t1");
    let first = stage_refund(&harness, &t1, &order_id, 1000).await;
    let second = stage_refund(&harness, &t1, &order_id, 1000).await;

    let (status, _) = decide(&harness, &t1, &first.id).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = decide(&harness, &t1, &second.id).await;

    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a refund with no remaining money must be refused: {body}"
    );
    assert_eq!(
        harness.gateway.calls().len(),
        1,
        "no money may move for a refund that can no longer be honoured"
    );
    let (paid, refunded, _) = order_amounts(&harness.store, &order_id).await;
    assert_eq!((paid, refunded), (1000, 1000));
}

#[tokio::test]
async fn platform_rows_cannot_be_refunded_and_foreign_refunds_are_hidden() {
    let harness = Harness::tenant_scoped();
    seed_product(&harness.store, "sku-scope", 1000).await;
    let t2_order = paid_order(
        &harness.store,
        "co-t2-refund",
        Some("t2"),
        "buyer-t2",
        "sku-scope",
        1,
        Some("pay_t2_refund"),
    )
    .await;
    let platform_order = paid_order(
        &harness.store,
        "co-platform",
        None,
        "buyer-platform",
        "sku-scope",
        1,
        Some("pay_platform"),
    )
    .await;

    let t1 = tenant_operator("t1");
    let t2_refund = stage_refund(&harness, &tenant_operator("t2"), &t2_order, 500).await;
    let (status, body) = decide(&harness, &t1, &t2_refund.id).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "another tenant's refund must not be decidable: {body}"
    );
    assert!(harness.gateway.calls().is_empty());

    let platform_refund = stage_refund(&harness, &platform_operator(), &platform_order, 500).await;
    let (status, body) = decide(&harness, &platform_operator(), &platform_refund.id).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a gateway refund needs a tenant, never a NULL-tenant order: {body}"
    );
    assert!(harness.gateway.calls().is_empty());
}
