//! Inbox read/unread/assign and delivery CSV export (Task 16).

use forge_module_messaging::{
    DeliveryListFilter, DeliveryRecord, InboxFilter, InboxRecord, InboxStore, MemoryCampaignStore,
    MemoryInboxStore,
};
use forge_module_messaging_api::Recipient;

#[tokio::test]
async fn read_unread_all_read_and_assign() {
    let store = MemoryInboxStore::new();
    let a = InboxRecord::new(&Recipient::operator("alice"), "one", "body", 10);
    let b = InboxRecord::new(&Recipient::operator("alice"), "two", "body", 20);
    let id_a = a.id.clone();
    let id_b = b.id.clone();
    store.create(a).await.unwrap();
    store.create(b).await.unwrap();

    let (_, _, unread) = store
        .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(unread, 2);

    assert_eq!(
        store
            .mark_read(
                &Recipient::operator("alice"),
                std::slice::from_ref(&id_a),
                30
            )
            .await
            .unwrap(),
        1
    );
    let (_, _, unread) = store
        .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(unread, 1);

    assert_eq!(
        store
            .mark_unread(&Recipient::operator("alice"), std::slice::from_ref(&id_a))
            .await
            .unwrap(),
        1
    );
    let (_, _, unread) = store
        .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(unread, 2);

    assert_eq!(
        store
            .mark_all_read(&Recipient::operator("alice"), 40)
            .await
            .unwrap(),
        2
    );
    let (_, _, unread) = store
        .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(unread, 0);

    let moved = store
        .assign(
            &Recipient::operator("alice"),
            &[id_a.clone(), id_b.clone()],
            &Recipient::operator("bob"),
        )
        .await
        .unwrap();
    assert_eq!(moved, 2);
    let (alice_rows, alice_total, _) = store
        .page(&Recipient::operator("alice"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(alice_total, 0);
    assert!(alice_rows.is_empty());
    let (bob_rows, bob_total, _) = store
        .page(&Recipient::operator("bob"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(bob_total, 2);
    assert_eq!(bob_rows.len(), 2);
}

#[tokio::test]
async fn delivery_list_and_csv_shape() {
    let campaigns = MemoryCampaignStore::new();
    campaigns
        .save_delivery(DeliveryRecord {
            tenant_id: "default".into(),
            id: "d1".into(),
            campaign_id: Some("c1".into()),
            notification_id: None,
            user_id: "u1".into(),
            recipient_kind: "operator".into(),
            channel: "email".into(),
            address: Some("a@b.c".into()),
            status: "failed".into(),
            error: Some("smtp timeout".into()),
            attempts: 2,
            updated_at_unix: 100,
            title: Some("Hi".into()),
            body: Some("Body".into()),
            payload_json: None,
            provider: None,
            provider_message_id: None,
            error_class: Some("unknown".into()),
            next_attempt_at: None,
            lease_until: None,
        })
        .await
        .unwrap();
    campaigns
        .save_delivery(DeliveryRecord {
            tenant_id: "default".into(),
            id: "d2".into(),
            campaign_id: Some("c1".into()),
            notification_id: None,
            user_id: "u2".into(),
            recipient_kind: "operator".into(),
            channel: "sms".into(),
            address: None,
            status: "pending".into(),
            error: None,
            attempts: 0,
            updated_at_unix: 101,
            title: Some("Hi".into()),
            body: Some("Body".into()),
            payload_json: None,
            provider: None,
            provider_message_id: None,
            error_class: None,
            next_attempt_at: None,
            lease_until: None,
        })
        .await
        .unwrap();

    let (rows, total) = campaigns
        .list_deliveries(DeliveryListFilter {
            tenant_id: None,
            campaign_id: Some("c1".into()),
            limit: 50,
            ..DeliveryListFilter::default()
        })
        .await
        .unwrap();
    assert_eq!(total, 2);
    assert!(rows
        .iter()
        .any(|r| r.user_id == "u1" && r.channel == "email"));
    assert!(rows
        .iter()
        .any(|r| r.status == "pending" && r.attempts == 0));

    let csv = deliveries_csv(&rows);
    assert!(csv.starts_with("id,campaign_id,user_id,channel,"));
    assert!(csv.contains("d1,c1,u1,email,a@b.c,failed,smtp timeout,2,100"));
    assert!(csv.contains("d2,c1,u2,sms,,pending,,0,101"));
    assert!(csv.contains("user_id"));
    assert!(csv.contains("attempts"));
}

fn deliveries_csv(rows: &[DeliveryRecord]) -> String {
    fn esc(raw: &str) -> String {
        if raw.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", raw.replace('"', "\"\""))
        } else {
            raw.to_string()
        }
    }
    let mut out = String::from(
        "id,campaign_id,user_id,channel,address,status,error,attempts,updated_at_unix\n",
    );
    for row in rows {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            esc(&row.id),
            esc(row.campaign_id.as_deref().unwrap_or("")),
            esc(&row.user_id),
            esc(&row.channel),
            esc(row.address.as_deref().unwrap_or("")),
            esc(&row.status),
            esc(row.error.as_deref().unwrap_or("")),
            row.attempts,
            row.updated_at_unix,
        ));
    }
    out
}

use forge_module_messaging::*;
