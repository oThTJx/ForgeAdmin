//! Suppression / consent: skipped send + audit (Task 18).

use forge_admin_runtime::{AuditSink, MemoryAuditLog};
use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext};
use forge_module_messaging::{
    new_suppression_id, CampaignStore, LogEmailTransport, LogSmsTransport, MapRecipientDirectory,
    MemoryCampaignStore, MemoryInboxStore, MemorySuppressionStore, MessagingService, RealtimeHub,
    StaticAudienceResolver, SuppressionRecord, SuppressionStore,
};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessagePublisher, RecipientContact,
};
use std::sync::Arc;

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("admin".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: None,
        trace_id: "test".into(),
        actor: ActorKind::User,
    }
}

#[tokio::test]
async fn suppressed_recipient_is_skipped() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let suppressions = Arc::new(MemorySuppressionStore::new());
    suppressions
        .add(SuppressionRecord {
            id: new_suppression_id(),
            channel: "email".into(),
            address: "skip@example.com".into(),
            reason: Some("opt-out".into()),
            created_by: Some("admin".into()),
            created_at_unix: 1,
        })
        .await
        .unwrap();

    let recipients = Arc::new(MapRecipientDirectory::from_pairs([(
        "u1",
        RecipientContact {
            email: Some("skip@example.com".into()),
            phone: None,
        },
    )]));
    let svc = MessagingService::new(
        inbox,
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        recipients,
        suppressions,
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(LogEmailTransport),
        Arc::new(LogSmsTransport),
    );

    let key = IdempotencyKey::new("consent-skip-key-00000001").unwrap();
    svc.publish_campaign(
        &ctx(),
        &key,
        CampaignRequest {
            title: "Hi".into(),
            body: "Body".into(),
            level: "info".into(),
            link: None,
            audience: Audience::Users {
                ids: vec!["u1".into()],
            },
            channels: vec![Channel::Email],
            draft_id: None,
        },
    )
    .await
    .unwrap();

    let (rows, _) = campaigns.list_deliveries(None, 0, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "skipped");
    assert_eq!(rows[0].error.as_deref(), Some("suppressed"));
    assert_eq!(rows[0].address.as_deref(), Some("skip@example.com"));
}

#[tokio::test]
async fn suppression_add_remove_and_audit() {
    let store = MemorySuppressionStore::new();
    let audit = MemoryAuditLog::shared();

    let id = new_suppression_id();
    store
        .add(SuppressionRecord {
            id: id.clone(),
            channel: "sms".into(),
            address: "+15550001".into(),
            reason: Some("stop".into()),
            created_by: Some("ops".into()),
            created_at_unix: 10,
        })
        .await
        .unwrap();
    assert!(store.is_suppressed("sms", "+15550001").await.unwrap());
    assert!(store.is_suppressed("sms", "+15550001").await.unwrap());

    audit
        .append(forge_admin_runtime::AuditEntry::new(
            Some("ops".into()),
            "messaging.suppressions",
            Some(id.clone()),
            "create",
            None,
            Some(serde_json::json!({ "channel": "sms", "address": "+15550001" })),
        ))
        .await
        .unwrap();

    assert!(store.remove(&id).await.unwrap());
    assert!(!store.is_suppressed("sms", "+15550001").await.unwrap());

    audit
        .append(forge_admin_runtime::AuditEntry::new(
            Some("ops".into()),
            "messaging.suppressions",
            Some(id.clone()),
            "delete",
            Some(serde_json::json!({ "id": id })),
            None,
        ))
        .await
        .unwrap();

    let entries = audit.list_recent(10).await;
    assert!(entries
        .iter()
        .any(|e| e.resource_id == "messaging.suppressions" && e.action == "create"));
    assert!(entries
        .iter()
        .any(|e| e.resource_id == "messaging.suppressions" && e.action == "delete"));
}
