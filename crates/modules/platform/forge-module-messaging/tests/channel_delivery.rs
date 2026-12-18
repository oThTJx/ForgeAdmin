//! Recipient resolution + honest channel delivery (Task 17).

mod support;

use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    DeliveryListFilter, DisabledSmsTransport, EmptyRecipientDirectory, FailEmailTransport,
    MapRecipientDirectory, MemoryCampaignStore, MemoryInboxStore, MemorySuppressionStore,
    MessagingService, RealtimeHub, StaticAudienceResolver,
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

fn req(channels: Vec<Channel>) -> CampaignRequest {
    CampaignRequest {
        title: "Hi".into(),
        body: "Body".into(),
        level: "info".into(),
        link: None,
        category: Some(MessageCategory::Ops),
        audience: Audience::Users {
            ids: vec!["u1".into()],
        },
        channels,
        draft_id: None,
        locale: None,
        sms_template_key: None,
        sms_params: Default::default(),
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
    let svc = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("channel-email-ok-00000001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].address.as_deref(), Some("u1@example.com"));
    assert_eq!(rows[0].status, "sent");
    assert!(rows[0].title.is_some() && rows[0].body.is_some());

    let stats = campaigns.delivery_stats(None, None).await.unwrap();
    assert_eq!((stats.total, stats.sent, stats.failed), (1, 1, 0));
    let campaign_id = rows[0].campaign_id.clone().unwrap();
    let per = campaigns.delivery_stats_for(&[campaign_id]).await.unwrap();
    assert_eq!(per.values().next().map(|s| s.sent), Some(1));
}

#[tokio::test]
async fn manual_retry_requeues_failed_delivery() {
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
    let failing = MessagingService::from_parts(
        inbox.clone(),
        campaigns.clone(),
        audience.clone(),
        recipients.clone(),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(FailEmailTransport::new(
            forge_module_messaging_api::SendErrorClass::Permanent,
            "smtp down",
        )),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("retry-failed-key-0000001").unwrap();
    failing
        .publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(rows[0].status, "failed");
    let delivery_id = rows[0].id.clone();

    let retrying = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    );
    let outcome = retrying
        .retry_deliveries(&ctx(), std::slice::from_ref(&delivery_id))
        .await
        .unwrap();
    assert_eq!((outcome.retried, outcome.skipped), (1, 0));
    let pending = campaigns.get_delivery(&delivery_id).await.unwrap().unwrap();
    assert_eq!(pending.status, "pending");
    assert_eq!(pending.attempts, 0);
    retrying.deliver_once(&delivery_id).await.unwrap();
    let row = campaigns.get_delivery(&delivery_id).await.unwrap().unwrap();
    assert_eq!(row.status, "sent");

    // Re-retrying a delivered row is a no-op.
    let again = retrying
        .retry_deliveries(&ctx(), std::slice::from_ref(&delivery_id))
        .await
        .unwrap();
    assert_eq!((again.retried, again.skipped), (0, 1));
}

#[tokio::test]
async fn retry_resolves_contact_added_after_failure() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: vec!["u1".into()],
    });
    let failing = MessagingService::from_parts(
        inbox.clone(),
        campaigns.clone(),
        audience.clone(),
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("retry-address-key-0000001").unwrap();
    failing
        .publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(rows[0].status, "failed");
    assert!(rows[0].address.is_none());
    let delivery_id = rows[0].id.clone();

    let retrying = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        audience,
        Arc::new(MapRecipientDirectory::from_pairs([(
            "u1",
            RecipientContact {
                email: Some("u1@example.com".into()),
                phone: None,
            },
        )])),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    );
    let outcome = retrying
        .retry_deliveries(&ctx(), std::slice::from_ref(&delivery_id))
        .await
        .unwrap();
    assert_eq!((outcome.retried, outcome.skipped), (1, 0));
    let pending = campaigns.get_delivery(&delivery_id).await.unwrap().unwrap();
    assert_eq!(pending.status, "pending");
    assert_eq!(pending.address.as_deref(), Some("u1@example.com"));
    retrying.deliver_once(&delivery_id).await.unwrap();
    let row = campaigns.get_delivery(&delivery_id).await.unwrap().unwrap();
    assert_eq!(row.status, "sent");
    assert_eq!(row.address.as_deref(), Some("u1@example.com"));
}

#[tokio::test]
async fn missing_address_marks_failed_never_sent() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: vec!["u1".into()],
    });
    let svc = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        audience,
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("channel-missing-addr-00001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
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
    let svc = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        sms,
    );
    let caps = svc.channel_capabilities().await.unwrap();
    assert!(!caps.sms.configured);
    assert!(caps
        .sms
        .reason
        .as_deref()
        .unwrap_or("")
        .contains("no vendor"));

    let mut body = req(vec![Channel::Sms]);
    body.sms_template_key = Some("notification.broadcast".into());
    let key = IdempotencyKey::new("channel-sms-disabled-0001").unwrap();
    let err = svc
        .publish_campaign(&ctx(), &key, body)
        .await
        .expect_err("unconfigured SMS must fail closed at publish");
    assert!(
        err.to_string().contains("no vendor configured")
            || err.to_string().contains("mapping")
            || err.to_string().contains("SMS"),
        "{err}"
    );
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
    let svc = MessagingService::from_parts(
        inbox,
        campaigns.clone(),
        audience,
        recipients,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(FailEmailTransport::new(
            forge_module_messaging_api::SendErrorClass::Transient,
            "smtp connection refused",
        )),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("channel-smtp-fail-0000001").unwrap();
    svc.publish_campaign(&ctx(), &key, req(vec![Channel::Email]))
        .await
        .unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].address.as_deref(), Some("u1@example.com"));
    // Transient SMTP failures defer (pending) rather than marking sent.
    assert_ne!(rows[0].status, "sent");
    assert!(
        rows[0].status == "pending" || rows[0].status == "failed",
        "status={}",
        rows[0].status
    );
}

use forge_module_messaging::*;
