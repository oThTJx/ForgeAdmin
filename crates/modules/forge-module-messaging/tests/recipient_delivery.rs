//! Delivery identity: a member delivery must resolve through the member
//! directory and stay stamped as `member`.

mod support;

use forge_kernel::core::{ActorKind, Identity, ModuleContext};
use forge_module_messaging::{
    EmptyRecipientDirectory,
    CampaignStore, DeliveryListFilter, DeliveryRecord, KindDispatchDirectory,
    MapRecipientDirectory, MemoryCampaignStore, MemoryInboxStore, MemorySuppressionStore,
    MessagingService, RealtimeHub, StaticAudienceResolver,
};
use forge_kernel::core::IdempotencyKey;
use forge_module_messaging_api::{
    Channel, MemberAudience, MemberAudienceResolver, MemberCampaignRequest, MessagePublisher,
    MsgFuture, Recipient, RecipientKind, RecipientNotifyRequest,
    DeliveryReceipt, EmailMessage, EmailTransport, RecipientContact, SendFuture, SenderInfo,
    SmsMessage, SmsTransport,
};
use std::sync::{Arc, Mutex};

struct RecordingEmail {
    sent: Arc<Mutex<Vec<String>>>,
}

impl EmailTransport for RecordingEmail {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("test")
    }

    fn send<'a>(&'a self, message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        let sent = self.sent.clone();
        Box::pin(async move {
            sent.lock()
                .expect("sent log")
                .push(message.to.clone());
            Ok(DeliveryReceipt::accepted(Some("rec".into())))
        })
    }
}

struct NoopSms;

impl SmsTransport for NoopSms {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("test")
    }

    fn send_message<'a>(&'a self, _message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async { Ok(DeliveryReceipt::accepted(Some("rec".into()))) })
    }
}

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("op1".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: None,
        trace_id: "test".into(),
        actor: ActorKind::User,
    }
}

fn contact(email: &str) -> RecipientContact {
    RecipientContact {
        email: Some(email.into()),
        phone: None,
    }
}

fn member_delivery() -> DeliveryRecord {
    DeliveryRecord {
        id: "d-member".into(),
        campaign_id: None,
        notification_id: None,
        user_id: "shared".into(),
        recipient_kind: "member".into(),
        channel: "email".into(),
        address: None,
        status: "failed".into(),
        error: Some("missing email".into()),
        attempts: 0,
        updated_at_unix: 1,
        title: Some("Title".into()),
        body: Some("Body".into()),
        payload_json: None,
        provider: None,
        provider_message_id: None,
        error_class: None,
        next_attempt_at: None,
        lease_until: None,
    }
}

/// The same id exists in both identity spaces with different addresses. A member
/// delivery must be re-resolved through the member directory, never the
/// operator one, and must keep its `member` stamp.
#[tokio::test]
async fn member_delivery_resolves_member_address_and_keeps_member_kind() {
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let sent = Arc::new(Mutex::new(Vec::new()));
    campaigns
        .insert_delivery_if_absent(member_delivery())
        .await
        .expect("seed delivery");

    let directory = Arc::new(KindDispatchDirectory::new(
        Arc::new(MapRecipientDirectory::from_pairs([(
            "shared",
            contact("ops@example.test"),
        )])),
        Arc::new(MapRecipientDirectory::from_pairs([(
            "shared",
            contact("member@example.test"),
        )])),
    ));

    let service = MessagingService::from_parts(
        Arc::new(MemoryInboxStore::new()),
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["shared".into()],
        }),
        directory,
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(RecordingEmail { sent: sent.clone() }),
        Arc::new(NoopSms),
    );

    let outcome = service
        .retry_deliveries(&ctx(), &["d-member".to_string()])
        .await
        .expect("retry");
    assert_eq!(outcome.retried, 1, "the row must be re-queued: {outcome:?}");

    // With no job queue bound, retry resets the row to `pending`; the sweeper
    // would claim it in production, so drive the send directly here.
    service.deliver_once("d-member").await.expect("deliver");

    assert_eq!(
        sent.lock().expect("sent log").as_slice(),
        ["member@example.test"],
        "member delivery must resolve through the member directory"
    );

    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .expect("list");
    assert_eq!(rows[0].recipient_kind, "member");
    assert_eq!(rows[0].address.as_deref(), Some("member@example.test"));
}

/// Every C-end notification must land in the member identity space on both the
/// inbox row and the delivery row, and resolve through the member directory.
#[tokio::test]
async fn notify_recipient_writes_member_inbox_and_member_delivery() {
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let sent = Arc::new(Mutex::new(Vec::new()));
    let service = MessagingService::from_parts(
        Arc::new(MemoryInboxStore::new()),
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        Arc::new(KindDispatchDirectory::new(
            Arc::new(MapRecipientDirectory::from_pairs([(
                "m1",
                contact("ops-m1@example.test"),
            )])),
            Arc::new(MapRecipientDirectory::from_pairs([(
                "m1",
                contact("member-m1@example.test"),
            )])),
        )),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(RecordingEmail { sent: sent.clone() }),
        Arc::new(NoopSms),
    );

    let key = IdempotencyKey::new("member-notify-key-0000001").unwrap();
    let build = || RecipientNotifyRequest {
        recipient: Recipient {
            kind: RecipientKind::Member,
            id: "m1".into(),
        },
        title: "Hi".into(),
        body: "There".into(),
        level: "info".into(),
        link: None,
        category: None,
        source_module: Some("forge.module.mall".into()),
        channels: vec![Channel::InApp, Channel::Email],
    };
    let id = service.notify_recipient(&ctx(), &key, build()).await.expect("notify");
    assert!(!id.is_empty());

    let (rows, total, _) = service
        .inbox()
        .page(
            &Recipient {
                kind: RecipientKind::Member,
                id: "m1".into(),
            },
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .expect("member inbox");
    assert_eq!(total, 1, "the member inbox must receive the row");
    assert_eq!(rows[0].recipient_kind, "member");

    let (deliveries, _) = campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .expect("deliveries");
    assert_eq!(deliveries.len(), 1);
    assert_eq!(deliveries[0].recipient_kind, "member");
    assert_eq!(sent.lock().expect("sent").as_slice(), ["member-m1@example.test"]);

    // Replay returns the same subject id and writes nothing new.
    let replay = service.notify_recipient(&ctx(), &key, build()).await.expect("replay");
    assert_eq!(id, replay);
    assert_eq!(sent.lock().expect("sent").len(), 1);
}

/// Resolves every requested member id so the test controls the audience.
struct StaticMembers;

impl MemberAudienceResolver for StaticMembers {
    fn resolve_member_ids<'a>(&'a self, audience: &'a MemberAudience) -> MsgFuture<'a, Vec<String>> {
        Box::pin(async move {
            Ok(match audience {
                MemberAudience::All => vec!["m1".into(), "m2".into()],
                MemberAudience::Members { ids } => ids.clone(),
            })
        })
    }
}

fn member_campaign() -> MemberCampaignRequest {
    MemberCampaignRequest {
        title: "Member broadcast".into(),
        body: "Hello members".into(),
        level: "info".into(),
        link: None,
        category: None,
        audience: MemberAudience::Members {
            ids: vec!["m1".into()],
        },
        channels: vec![Channel::InApp],
        locale: None,
        sms_template_key: None,
        sms_params: Default::default(),
    }
}

fn member_campaign_service(campaigns: Arc<MemoryCampaignStore>) -> MessagingService {
    MessagingService::from_parts(
        Arc::new(MemoryInboxStore::new()),
        campaigns,
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(RecordingEmail {
            sent: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(NoopSms),
    )
    .with_member_audience(Arc::new(StaticMembers))
}

/// A member campaign writes into the member identity space only.
#[tokio::test]
async fn member_campaign_writes_member_inbox_rows_only() {
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let service = member_campaign_service(campaigns.clone());
    let key = IdempotencyKey::new("member-campaign-key-0000001").unwrap();
    let id = service
        .publish_member_campaign(&ctx(), &key, member_campaign())
        .await
        .expect("publish member campaign");
    assert!(!id.is_empty());

    let (member_rows, member_total, _) = service
        .inbox()
        .page(
            &Recipient {
                kind: RecipientKind::Member,
                id: "m1".into(),
            },
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .expect("member inbox");
    assert_eq!(member_total, 1, "the member must receive the broadcast");
    assert_eq!(member_rows[0].recipient_kind, "member");

    let (operator_rows, operator_total, _) = service
        .inbox()
        .page(
            &Recipient {
                kind: RecipientKind::Operator,
                id: "m1".into(),
            },
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .expect("operator inbox");
    assert_eq!(operator_total, 0, "the operator space must stay untouched");
    assert!(operator_rows.is_empty());

    // Replay returns the same campaign and writes nothing new.
    let replay = service
        .publish_member_campaign(&ctx(), &key, member_campaign())
        .await
        .expect("replay");
    assert_eq!(id, replay);
    let (_, again, _) = service
        .inbox()
        .page(
            &Recipient {
                kind: RecipientKind::Member,
                id: "m1".into(),
            },
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .expect("member inbox");
    assert_eq!(again, 1);
}

/// Without a bound resolver a member campaign is refused (503), not mis-targeted.
#[tokio::test]
async fn member_campaign_without_resolver_is_unavailable() {
    let service = MessagingService::from_parts(
        Arc::new(MemoryInboxStore::new()),
        Arc::new(MemoryCampaignStore::new()),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(RecordingEmail {
            sent: Arc::new(Mutex::new(Vec::new())),
        }),
        Arc::new(NoopSms),
    );
    let key = IdempotencyKey::new("member-campaign-key-0000002").unwrap();
    let err = service
        .publish_member_campaign(&ctx(), &key, member_campaign())
        .await
        .expect_err("no resolver must refuse");
    assert!(
        matches!(err, forge_module_messaging_api::ApiError::Unavailable(_)),
        "{err:?}"
    );
}
