use forge_module_integrations::{
    MemoryPaymentEventStore, PaymentEventFilter, PaymentEventStatus, PaymentEventStore,
    SettlementClaim,
};

#[tokio::test]
async fn filters_payment_events_by_provider_and_status() {
    let store = MemoryPaymentEventStore::new();
    store
        .claim_settlement(SettlementClaim {
            provider: "wechat_pay",
            event_id: "evt-1",
            summary: "paid",
            out_trade_no: Some("order-1"),
            amount_cents: Some(100),
            trade_state: Some("SUCCESS"),
            status: PaymentEventStatus::Enqueued,
        })
        .await
        .unwrap();
    store
        .claim_settlement(SettlementClaim {
            provider: "alipay",
            event_id: "evt-2",
            summary: "failed",
            out_trade_no: Some("order-2"),
            amount_cents: Some(200),
            trade_state: Some("TRADE_SUCCESS"),
            status: PaymentEventStatus::EnqueueFailed,
        })
        .await
        .unwrap();

    let (rows, total) = store
        .list_filtered(
            0,
            20,
            &PaymentEventFilter {
                provider: Some("wechat_pay".into()),
                status: Some(PaymentEventStatus::Enqueued),
            },
        )
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].event_id, "evt-1");
}
