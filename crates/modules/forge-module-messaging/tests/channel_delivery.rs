//! Recipient resolution + honest channel delivery (Task 17).

use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext};
use forge_module_messaging::{
    CampaignStore, DisabledSmsTransport, EmptyRecipientDirectory, FailEmailTransport,
    LogEmailTransport, LogSmsTransport, MapRecipientDirectory, MemoryCampaignStore,
    MemoryInboxStore, MemorySuppressionStore, MessagingService, RealtimeHub,
    StaticAudienceResolver,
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

fn req(channels: Vec<Channel>) -> CampaignRequest {
    CampaignRequest {
        title: "Hi".into(),
        body: "Body".into(),
        level: "info".into(),
        link: None,
        audience: Audience::Users {
            ids: vec!["u1".into()],
        },
        channels,
        draft_id: None,
    }
}

#[tokio::test]
async fn resolves_email_and_records_address() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: vec!["u1".into()],
    });
    let recipients = Arc::new(MapRecipientDirectory::from_pairs([(
        "u1",
        RecipientContact {
            email: Some("u1@example.com".into()),
            phone: None,
        },
    )]));
    let svc = MessagingService::new(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(LogEmailTransport),
        Arc::new(LogSmsTransport),
    );
    let key = IdempotencyKey::new("channel-email-ok-00000001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns.list_deliveries(None, 0, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].address.as_deref(), Some("u1@example.com"));
    assert_eq!(rows[0].status, "sent");
}

#[tokio::test]
async fn missing_address_marks_failed_never_sent() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: vec!["u1".into()],
    });
    let svc = MessagingService::new(
        inbox,
        campaigns.clone(),
        audience,
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(LogEmailTransport),
        Arc::new(LogSmsTransport),
    );
    let key = IdempotencyKey::new("channel-missing-addr-00001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns.list_deliveries(None, 0, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].address.is_none());
    assert_eq!(rows[0].status, "failed");
    assert!(rows[0]
        .error
        .as_deref()
        .unwrap_or("")
        .contains("missing email"));
}

#[tokio::test]
async fn sms_disabled_path_records_failure() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: vec!["u1".into()],
    });
    let recipients = Arc::new(MapRecipientDirectory::from_pairs([(
        "u1",
        RecipientContact {
            email: None,
            phone: Some("+15551212".into()),
        },
    )]));
    let sms = Arc::new(DisabledSmsTransport::new("no vendor configured"));
    let svc = MessagingService::new(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(LogEmailTransport),
        sms,
    );
    assert!(!svc.channel_capabilities().sms);
    assert!(svc
        .channel_capabilities()
        .sms_disabled_reason
        .as_deref()
        .unwrap_or("")
        .contains("no vendor"));

    let key = IdempotencyKey::new("channel-sms-disabled-0001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Sms]))
        .await
        .unwrap();
    let (rows, _) = campaigns.list_deliveries(None, 0, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, "failed");
    assert!(rows[0]
        .error
        .as_deref()
        .unwrap_or("")
        .contains("no vendor configured"));
}

#[tokio::test]
async fn smtp_failure_never_marks_sent() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: vec!["u1".into()],
    });
    let recipients = Arc::new(MapRecipientDirectory::from_pairs([(
        "u1",
        RecipientContact {
            email: Some("u1@example.com".into()),
            phone: None,
        },
    )]));
    let svc = MessagingService::new(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(FailEmailTransport::new("smtp connection refused")),
        Arc::new(LogSmsTransport),
    );
    let key = IdempotencyKey::new("channel-smtp-fail-0000001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns.list_deliveries(None, 0, 10).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].address.as_deref(), Some("u1@example.com"));
    assert_eq!(rows[0].status, "failed");
    assert!(rows[0]
        .error
        .as_deref()
        .unwrap_or("")
        .contains("smtp connection refused"));
}
