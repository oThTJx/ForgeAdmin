//! Suppression / consent: skipped send + audit (Task 18).

mod support;

use forge_admin_runtime::{AuditSink, MemoryAuditLog};
use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    new_suppression_id, DeliveryListFilter, FailEmailTransport, MapRecipientDirectory,
    MemoryCampaignStore, MemoryInboxStore, MemorySuppressionStore, MessagingService, RealtimeHub,
    StaticAudienceResolver, SuppressionRecord, SuppressionStore,
};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessageCategory, MessagePublisher, RecipientContact,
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
        tenant: Some(TenantId::new("default").expect("valid tenant")),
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
            tenant_id: "default".into(),
            id: new_suppression_id(),
            channel: "email".into(),
            address: "skip@example.com".into(),
            reason: Some("opt-out".into()),
            created_by: Some("admin".into()),
            created_at_unix: 1,
            source: "admin".into(),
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
    let svc = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        recipients,
        suppressions,
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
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
            category: Some(MessageCategory::Ops),
            audience: Audience::Users {
                ids: vec!["u1".into()],
            },
            channels: vec![Channel::Email],
            draft_id: None,
            locale: None,
            sms_template_key: None,
            sms_params: Default::default(),
        },
    )
    .await
    .unwrap();

    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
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
            tenant_id: "default".into(),
            id: id.clone(),
            channel: "sms".into(),
            address: "+15550001".into(),
            reason: Some("stop".into()),
            created_by: Some("ops".into()),
            created_at_unix: 10,
            source: "admin".into(),
        })
        .await
        .unwrap();
    assert!(store
        .is_suppressed("default", "sms", "+15550001")
        .await
        .unwrap());
    assert!(store
        .is_suppressed("default", "sms", "+15550001")
        .await
        .unwrap());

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

    assert!(store.remove("default", &id).await.unwrap());
    assert!(!store
        .is_suppressed("default", "sms", "+15550001")
        .await
        .unwrap());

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

#[tokio::test]
async fn retry_respects_opt_out_added_after_failure() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let suppressions = Arc::new(MemorySuppressionStore::new());
    let recipients = Arc::new(MapRecipientDirectory::from_pairs([(
        "u1",
        RecipientContact {
            email: Some("later@example.com".into()),
            phone: None,
        },
    )]));
    let svc = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        recipients,
        suppressions.clone(),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(FailEmailTransport::new(
            forge_module_messaging_api::SendErrorClass::Permanent,
            "smtp down",
        )),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("consent-retry-optout-0001").unwrap();
    svc.publish_campaign(
        &ctx(),
        &key,
        CampaignRequest {
            title: "Hi".into(),
            body: "Body".into(),
            level: "info".into(),
            link: None,
            category: Some(MessageCategory::Ops),
            audience: Audience::Users {
                ids: vec!["u1".into()],
            },
            channels: vec![Channel::Email],
            draft_id: None,
            locale: None,
            sms_template_key: None,
            sms_params: Default::default(),
        },
    )
    .await
    .unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(rows[0].status, "failed");
    let delivery_id = rows[0].id.clone();

    suppressions
        .add(SuppressionRecord {
            tenant_id: "default".into(),
            id: new_suppression_id(),
            channel: "email".into(),
            address: "later@example.com".into(),
            reason: Some("opt-out".into()),
            created_by: Some("u1".into()),
            created_at_unix: 2,
            source: "admin".into(),
        })
        .await
        .unwrap();

    let outcome = svc
        .retry_deliveries(&ctx(), std::slice::from_ref(&delivery_id))
        .await
        .unwrap();
    assert_eq!(
        (outcome.retried, outcome.failed, outcome.skipped),
        (0, 0, 1)
    );
    let row = campaigns.get_delivery(&delivery_id).await.unwrap().unwrap();
    assert_eq!(row.status, "failed");
}

#[tokio::test]
async fn suppression_matches_address_formatting_variants() {
    let store = MemorySuppressionStore::new();
    store
        .add(SuppressionRecord {
            tenant_id: "default".into(),
            id: "s1".into(),
            channel: "sms".into(),
            address: "+86 139-0000-1111".into(),
            reason: Some("manual".into()),
            created_by: Some("admin".into()),
            created_at_unix: 1,
            source: "admin".into(),
        })
        .await
        .unwrap();
    assert!(store
        .is_suppressed("default", "sms", "+8613900001111")
        .await
        .unwrap());
    assert!(store
        .is_suppressed("default", "sms", "+86 139 0000 1111")
        .await
        .unwrap());
    assert!(!store
        .is_suppressed("default", "sms", "+861390002222")
        .await
        .unwrap());
}

use forge_module_messaging::*;
