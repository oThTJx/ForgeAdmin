//! Payment settlement: decrypt, status/amount checks, claim+enqueue, replay (Task 19).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use forge_jobs::{JobEnvelope, JobError, JobQueue, JobQueueFuture, JobQueueStats};
use forge_module_integrations::{
    assert_amount_match, decrypt_wechat_resource, parse_alipay_settlement, parse_wechat_settlement,
    MemoryPaymentEventStore, PaymentEventStatus, PaymentEventStore, SettlementNotice,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[test]
fn wechat_success_parses_out_trade_no_and_amount() {
    let resource = json!({
        "out_trade_no": "ord-1",
        "trade_state": "SUCCESS",
        "amount": { "total": 199 }
    });
    let notice = parse_wechat_settlement(&resource).unwrap();
    assert_eq!(notice.out_trade_no, "ord-1");
    assert_eq!(notice.amount_cents, 199);
}

#[test]
fn wechat_non_success_rejected() {
    let resource = json!({
        "out_trade_no": "ord-1",
        "trade_state": "REFUND",
        "amount": { "total": 199 }
    });
    let err = parse_wechat_settlement(&resource).unwrap_err();
    assert!(err.contains("not SUCCESS"));
}

#[test]
fn wechat_resource_roundtrip_decrypt() {
    let key = b"0123456789abcdef0123456789abcdef"; // 32 bytes
    let nonce = b"123456789012"; // 12 bytes
    let aad = b"transaction";
    let plain = br#"{"out_trade_no":"ord-2","trade_state":"SUCCESS","amount":{"total":50}}"#;
    let cipher = Aes256Gcm::new_from_slice(key).unwrap();
    let nonce = Nonce::from(*nonce);
    let ct = cipher
        .encrypt(&nonce, aes_gcm::aead::Payload { msg: plain, aad })
        .unwrap();
    let b64 = base64::engine::general_purpose::STANDARD.encode(&ct);
    let decrypted = decrypt_wechat_resource(
        std::str::from_utf8(key).unwrap(),
        "transaction",
        "123456789012",
        &b64,
    )
    .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&decrypted).unwrap();
    let notice = parse_wechat_settlement(&value).unwrap();
    assert_eq!(notice.out_trade_no, "ord-2");
    assert_eq!(notice.amount_cents, 50);
}

#[test]
fn wechat_invalid_ciphertext_fails() {
    let err = decrypt_wechat_resource(
        "0123456789abcdef0123456789abcdef",
        "transaction",
        "123456789012",
        "AAAA",
    )
    .unwrap_err();
    assert!(err.contains("decrypt") || err.contains("base64") || err.contains("ciphertext"));
}

#[test]
fn alipay_closed_rejected() {
    let mut params = BTreeMap::new();
    params.insert("trade_status".into(), "TRADE_CLOSED".into());
    params.insert("out_trade_no".into(), "a1".into());
    params.insert("total_amount".into(), "1.00".into());
    let err = parse_alipay_settlement(&params).unwrap_err();
    assert!(err.contains("not success") || err.contains("TRADE_CLOSED"));
}

#[test]
fn alipay_success_amount_cents() {
    let mut params = BTreeMap::new();
    params.insert("trade_status".into(), "TRADE_SUCCESS".into());
    params.insert("out_trade_no".into(), "a1".into());
    params.insert("total_amount".into(), "12.34".into());
    let notice = parse_alipay_settlement(&params).unwrap();
    assert_eq!(notice.amount_cents, 1234);
}

#[test]
fn amount_mismatch_rejected() {
    let notice = SettlementNotice {
        out_trade_no: "o".into(),
        amount_cents: 100,
        trade_state: "SUCCESS".into(),
    };
    let err = assert_amount_match(&notice, Some(200)).unwrap_err();
    assert!(err.contains("mismatch"));
}

struct RecordingQueue {
    fail: bool,
    enqueued: Mutex<Vec<JobEnvelope>>,
}

impl JobQueue for RecordingQueue {
    fn enqueue(&self, job: JobEnvelope) -> JobQueueFuture<'_, ()> {
        Box::pin(async move {
            if self.fail {
                return Err(JobError::Message("enqueue boom".into()));
            }
            self.enqueued.lock().unwrap().push(job);
            Ok(())
        })
    }

    fn dequeue(&self) -> JobQueueFuture<'_, Option<JobEnvelope>> {
        Box::pin(async { Ok(None) })
    }

    fn len(&self) -> JobQueueFuture<'_, usize> {
        Box::pin(async { Ok(self.enqueued.lock().unwrap().len()) })
    }

    fn stats(&self) -> JobQueueFuture<'_, JobQueueStats> {
        Box::pin(async { Ok(JobQueueStats::default()) })
    }
}

#[tokio::test]
async fn claim_enqueue_and_duplicate_replay() {
    let events = MemoryPaymentEventStore::new();
    let notice = SettlementNotice {
        out_trade_no: "ord-9".into(),
        amount_cents: 10,
        trade_state: "SUCCESS".into(),
    };
    let fresh = events
        .claim_settlement(forge_module_integrations::SettlementClaim {
            provider: "wechat_pay",
            event_id: "evt-9",
            summary: "{}",
            out_trade_no: Some(&notice.out_trade_no),
            amount_cents: Some(notice.amount_cents),
            trade_state: Some(&notice.trade_state),
            status: PaymentEventStatus::Claimed,
        })
        .await
        .unwrap();
    assert!(fresh);

    let queue = Arc::new(RecordingQueue {
        fail: false,
        enqueued: Mutex::new(vec![]),
    });
    queue
        .enqueue(JobEnvelope::new(
            "payment.settled",
            json!({ "out_trade_no": notice.out_trade_no }),
        ))
        .await
        .unwrap();
    events.mark_enqueued("wechat_pay", "evt-9").await.unwrap();

    let again = events
        .claim_settlement(forge_module_integrations::SettlementClaim {
            provider: "wechat_pay",
            event_id: "evt-9",
            summary: "{}",
            out_trade_no: Some("ord-9"),
            amount_cents: Some(10),
            trade_state: Some("SUCCESS"),
            status: PaymentEventStatus::Claimed,
        })
        .await
        .unwrap();
    assert!(!again);
    let row = events.get("wechat_pay", "evt-9").await.unwrap().unwrap();
    assert_eq!(row.status, PaymentEventStatus::Enqueued);
    assert_eq!(queue.enqueued.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn enqueue_failure_is_visible_and_redriveable() {
    let events = MemoryPaymentEventStore::new();
    events
        .claim_settlement(forge_module_integrations::SettlementClaim {
            provider: "alipay",
            event_id: "evt-fail",
            summary: "{}",
            out_trade_no: Some("ord-f"),
            amount_cents: Some(1),
            trade_state: Some("TRADE_SUCCESS"),
            status: PaymentEventStatus::Claimed,
        })
        .await
        .unwrap();
    events
        .mark_enqueue_failed("alipay", "evt-fail", "enqueue boom")
        .await
        .unwrap();
    let row = events.get("alipay", "evt-fail").await.unwrap().unwrap();
    assert_eq!(row.status, PaymentEventStatus::EnqueueFailed);
    assert_eq!(row.enqueue_error.as_deref(), Some("enqueue boom"));
    let redrive = events.list_redriveable(10).await.unwrap();
    assert!(redrive.iter().any(|e| e.event_id == "evt-fail"));
}
