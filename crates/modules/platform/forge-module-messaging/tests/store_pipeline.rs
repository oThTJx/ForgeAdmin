use forge_module_messaging::{DeliveryRecord, MemoryCampaignStore};

fn pending(id: &str) -> DeliveryRecord {
    DeliveryRecord {
        tenant_id: "default".into(),
        id: id.into(),
        campaign_id: Some("c1".into()),
        notification_id: None,
        user_id: "u1".into(),
        recipient_kind: "operator".into(),
        channel: "email".into(),
        address: Some("a@b.c".into()),
        status: "pending".into(),
        error: None,
        attempts: 0,
        updated_at_unix: 50,
        title: None,
        body: None,
        payload_json: None,
        provider: None,
        provider_message_id: None,
        error_class: None,
        next_attempt_at: None,
        lease_until: None,
    }
}

fn sent(id: &str) -> DeliveryRecord {
    let mut row = pending(id);
    row.status = "sent".into();
    row
}

#[tokio::test]
async fn claim_then_crash_becomes_uncertain() {
    let st = MemoryCampaignStore::new();
    assert!(st.insert_delivery_if_absent(pending("d1")).await.unwrap());
    assert!(!st.insert_delivery_if_absent(pending("d1")).await.unwrap());
    assert!(st.claim_delivery("d1", 100, 120).await.unwrap());
    assert!(!st.claim_delivery("d1", 101, 120).await.unwrap());
    assert_eq!(st.reset_expired_leases(1_000).await.unwrap(), 1);
    let row = st.get_delivery("d1").await.unwrap().unwrap();
    assert_eq!(row.status, "uncertain");
    assert_eq!(row.error_class.as_deref(), Some("unknown"));
}

#[tokio::test]
async fn due_rows_ignore_terminal_statuses() {
    let st = MemoryCampaignStore::new();
    assert!(st.insert_delivery_if_absent(sent("d1")).await.unwrap());
    assert!(st.list_due_pending(10_000, 10).await.unwrap().is_empty());
}

#[tokio::test]
async fn deferred_row_becomes_due_after_next_attempt() {
    let st = MemoryCampaignStore::new();
    let mut row = pending("d2");
    row.next_attempt_at = Some(500);
    assert!(st.insert_delivery_if_absent(row).await.unwrap());
    assert!(st.list_due_pending(100, 10).await.unwrap().is_empty());
    let due = st.list_due_pending(500, 10).await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, "d2");
}

#[tokio::test]
async fn claim_retryable_resets_uncertain_attempts() {
    let st = MemoryCampaignStore::new();
    let mut row = pending("d3");
    row.status = "uncertain".into();
    row.attempts = 4;
    row.error_class = Some("unknown".into());
    assert!(st.insert_delivery_if_absent(row).await.unwrap());
    assert!(st
        .claim_retryable_delivery("d3", "u@example.com", 200)
        .await
        .unwrap());
    let row = st.get_delivery("d3").await.unwrap().unwrap();
    assert_eq!(row.status, "pending");
    assert_eq!(row.attempts, 0);
    assert!(row.error_class.is_none());
}

use forge_module_messaging::*;
