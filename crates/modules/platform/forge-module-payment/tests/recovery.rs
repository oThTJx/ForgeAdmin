use forge_jobs::{JobQueue, MemoryJobQueue};
use forge_module_integrations_api::ProviderKey;
use forge_module_payment::{
    MemoryPaymentStore, PaymentAttemptRecord, PaymentClock, PaymentRecovery, PaymentRefundRecord,
};
use forge_module_payment_api::{
    PaymentAttemptId, PaymentAttemptStatus, PaymentBindingId, PaymentMethodId, PaymentRefundId,
    PaymentRefundStatus, PaymentScene,
};
use std::sync::Arc;

struct Clock;

impl PaymentClock for Clock {
    fn now_unix(&self) -> u64 {
        1_000
    }
}

fn attempt(id: &str, status: PaymentAttemptStatus, updated_at_unix: u64) -> PaymentAttemptRecord {
    PaymentAttemptRecord {
        id: PaymentAttemptId::new(id),
        tenant_id: "acme".into(),
        method_id: PaymentMethodId::new("pm_1"),
        provider: ProviderKey::wechat(),
        scene: PaymentScene::WechatNative,
        binding_id: PaymentBindingId::new("binding_1"),
        application_id: "app_1".into(),
        merchant_credential_id: "merchant_1".into(),
        merchant_key_version_id: "merchant_1:1".into(),
        config_version: 1,
        source: "orders".into(),
        payable_id: format!("order_{id}"),
        out_trade_no: format!("trade_{id}"),
        amount_minor: 100,
        currency: "CNY".into(),
        status,
        idempotency_key: format!("idem_{id}"),
        request_sha256: format!("hash_{id}"),
        provider_trade_no: None,
        client_action_json: None,
        failure_code: None,
        failure_message: None,
        expires_at_unix: None,
        paid_at_unix: None,
        created_at_unix: updated_at_unix,
        updated_at_unix,
    }
}

fn refund(id: &str, updated_at_unix: u64) -> PaymentRefundRecord {
    refund_with_status(id, updated_at_unix, PaymentRefundStatus::Submitting)
}

fn refund_with_status(
    id: &str,
    updated_at_unix: u64,
    status: PaymentRefundStatus,
) -> PaymentRefundRecord {
    PaymentRefundRecord {
        id: PaymentRefundId::new(id),
        tenant_id: "acme".into(),
        attempt_id: PaymentAttemptId::new("pay_paid"),
        out_refund_no: format!("refund_trade_{id}"),
        amount_minor: 50,
        currency: "CNY".into(),
        status,
        provider_refund_id: None,
        idempotency_key: format!("refund_idem_{id}"),
        request_sha256: format!("refund_hash_{id}"),
        failure_code: None,
        failure_message: None,
        created_at_unix: updated_at_unix,
        updated_at_unix,
    }
}

#[tokio::test]
async fn stale_submitting_payment_and_refund_are_recovered_and_queued() {
    let store = Arc::new(MemoryPaymentStore::new());
    store
        .create_attempt(attempt("pay_stale", PaymentAttemptStatus::Submitting, 100))
        .await
        .unwrap();
    store
        .create_attempt(attempt("pay_recent", PaymentAttemptStatus::Submitting, 900))
        .await
        .unwrap();
    store
        .create_attempt(attempt("pay_paid", PaymentAttemptStatus::Paid, 100))
        .await
        .unwrap();
    store
        .create_refund(refund("refund_stale", 100))
        .await
        .unwrap();
    let queue = Arc::new(MemoryJobQueue::new());
    let recovery = PaymentRecovery::with_clock(store.clone(), queue.clone(), Arc::new(Clock));

    let report = recovery.recover(300, 100).await.unwrap();

    assert_eq!(report.attempts_recovered, 1);
    assert_eq!(report.refunds_recovered, 1);
    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay_stale"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Unknown
    );
    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay_recent"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Submitting
    );
    assert_eq!(
        store
            .get_refund("acme", &PaymentRefundId::new("refund_stale"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentRefundStatus::Unknown
    );
    assert_eq!(queue.len().await.unwrap(), 2);
}

#[tokio::test]
async fn pending_refunds_are_requeued_for_reconciliation() {
    let store = Arc::new(MemoryPaymentStore::new());
    store
        .create_attempt(attempt("pay_paid_pending", PaymentAttemptStatus::Paid, 100))
        .await
        .unwrap();
    let mut pending = refund_with_status("refund_pending", 100, PaymentRefundStatus::Pending);
    pending.attempt_id = PaymentAttemptId::new("pay_paid_pending");
    store.create_refund(pending).await.unwrap();
    let queue = Arc::new(MemoryJobQueue::new());
    let recovery = PaymentRecovery::with_clock(store.clone(), queue.clone(), Arc::new(Clock));

    let report = recovery.recover(300, 100).await.unwrap();

    assert_eq!(report.refunds_recovered, 0);
    assert_eq!(queue.len().await.unwrap(), 1);
}

#[tokio::test]
async fn expired_attempts_are_requeued() {
    let store = Arc::new(MemoryPaymentStore::new());
    let mut pending = attempt("pay_expired", PaymentAttemptStatus::Pending, 100);
    pending.expires_at_unix = Some(100);
    store.create_attempt(pending).await.unwrap();
    let queue = Arc::new(MemoryJobQueue::new());
    let recovery = PaymentRecovery::with_clock(store.clone(), queue.clone(), Arc::new(Clock));

    recovery.recover(300, 100).await.unwrap();

    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay_expired"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Pending
    );
    assert_eq!(queue.len().await.unwrap(), 1);
}

#[tokio::test]
async fn submitting_attempt_past_expiry_is_scanned() {
    let store = Arc::new(MemoryPaymentStore::new());
    let mut submitting = attempt("pay_submitting", PaymentAttemptStatus::Submitting, 100);
    submitting.expires_at_unix = Some(100);
    store.create_attempt(submitting).await.unwrap();
    let queue = Arc::new(MemoryJobQueue::new());
    let recovery = PaymentRecovery::with_clock(store.clone(), queue.clone(), Arc::new(Clock));

    // older_than larger than now so the stale-submitting loop does not also match.
    recovery.recover(2_000, 100).await.unwrap();

    assert_eq!(
        store
            .get_attempt("acme", &PaymentAttemptId::new("pay_submitting"))
            .await
            .unwrap()
            .unwrap()
            .status,
        PaymentAttemptStatus::Unknown
    );
    assert_eq!(queue.len().await.unwrap(), 1);
}

use forge_module_payment::*;
