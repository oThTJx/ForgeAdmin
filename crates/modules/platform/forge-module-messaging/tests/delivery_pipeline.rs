//! Classified deliver / redispatch / manual retry coverage.

mod support;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use forge_kernel::core::{ActorKind, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    DeliveryRecord, EmptyRecipientDirectory, FailEmailTransport, LogEmailTransport,
    MemoryCampaignStore, MemoryIdempotencyStore, MemoryInboxStore, MemoryRecipientSnapshotStore,
    MemorySuppressionStore, MessagingService, MessagingServiceDeps, RateLimitedEmailTransport,
    RealtimeHub, StaticAudienceResolver,
};
use forge_module_messaging_api::{
    DeliveryReceipt, EmailMessage, EmailTransport, MessagePublisher, SendErrorClass, SendFuture,
    SenderInfo,
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("admin".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: Some(TenantId::new("default").expect("valid tenant")),
        trace_id: "delivery-test".into(),
        actor: ActorKind::User,
    }
}

struct CountingEmailTransport {
    sent: AtomicU64,
}

impl CountingEmailTransport {
    fn new() -> Self {
        Self {
            sent: AtomicU64::new(0),
        }
    }

    fn sent_count(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}

impl EmailTransport for CountingEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("count")
    }

    fn send<'a>(&'a self, _message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        self.sent.fetch_add(1, Ordering::Relaxed);
        Box::pin(async { Ok(DeliveryReceipt::accepted(Some("count-1".into()))) })
    }
}

struct Harness {
    svc: MessagingService,
    campaigns: Arc<MemoryCampaignStore>,
    email_count: Option<Arc<CountingEmailTransport>>,
}

impl Harness {
    fn with_email(email: Arc<dyn EmailTransport>) -> Self {
        let campaigns = Arc::new(MemoryCampaignStore::new());
        let svc = MessagingService::new(MessagingServiceDeps {
            inbox: Arc::new(MemoryInboxStore::new()),
            campaigns: campaigns.clone(),
            audience: Arc::new(StaticAudienceResolver {
                all_user_ids: vec!["u1".into()],
            }),
            recipients: Arc::new(EmptyRecipientDirectory),
            suppressions: Arc::new(MemorySuppressionStore::new()),
            hub: Arc::new(RealtimeHub::new()),
            queue: None,
            email,
            sms: Arc::new(support::TestSmsTransport),
            idempotency: Arc::new(MemoryIdempotencyStore::new()),
            snapshot: Arc::new(MemoryRecipientSnapshotStore::new()),
            templates: Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
            template_store: Arc::new(forge_module_messaging::MemoryTemplateStore::seeded()),
            policy: None,
        });
        Self {
            svc,
            campaigns,
            email_count: None,
        }
    }

    fn counting() -> Self {
        let counter = Arc::new(CountingEmailTransport::new());
        let mut h = Self::with_email(counter.clone());
        h.email_count = Some(counter);
        h
    }

    async fn delivery(&self) -> String {
        let id = format!("del-{}", now());
        let row = DeliveryRecord {
            tenant_id: "default".into(),
            id: id.clone(),
            campaign_id: Some("camp-1".into()),
            notification_id: None,
            user_id: "u1".into(),
            recipient_kind: "operator".into(),
            channel: "email".into(),
            address: Some("u1@example.com".into()),
            status: "pending".into(),
            error: None,
            attempts: 0,
            updated_at_unix: now(),
            title: Some("Hello".into()),
            body: Some("World".into()),
            payload_json: None,
            provider: None,
            provider_message_id: None,
            error_class: None,
            next_attempt_at: None,
            lease_until: None,
        };
        assert!(self.campaigns.insert_delivery_if_absent(row).await.unwrap());
        id
    }

    async fn run_deliver(&self, id: &str) {
        self.svc.deliver_once(id).await.unwrap();
    }

    async fn run_redispatch(&self) {
        self.svc.redispatch_once().await.unwrap();
    }

    async fn row(&self, id: &str) -> DeliveryRecord {
        self.campaigns
            .get_delivery(id)
            .await
            .unwrap()
            .expect("delivery")
    }

    async fn claimed_then_crashed(&self) -> String {
        let id2 = format!("crash-{}", now());
        let row = DeliveryRecord {
            tenant_id: "default".into(),
            id: id2.clone(),
            campaign_id: Some("camp-crash".into()),
            notification_id: None,
            user_id: "u-crash".into(),
            recipient_kind: "operator".into(),
            channel: "email".into(),
            address: Some("crash@example.com".into()),
            status: "sending".into(),
            error: None,
            attempts: 1,
            updated_at_unix: 10,
            title: Some("Hello".into()),
            body: Some("World".into()),
            payload_json: None,
            provider: None,
            provider_message_id: None,
            error_class: None,
            next_attempt_at: None,
            lease_until: Some(10),
        };
        assert!(self.campaigns.insert_delivery_if_absent(row).await.unwrap());
        id2
    }

    async fn retry(&self, id: &str) -> Result<(), String> {
        self.svc
            .retry_deliveries(&ctx(), &[id.to_string()])
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn sent_count(&self) -> u64 {
        self.email_count
            .as_ref()
            .map(|c| c.sent_count())
            .unwrap_or(0)
    }
}

#[tokio::test]
async fn permanent_once_transient_defers_rate_limit_defers() {
    let h = Harness::with_email(Arc::new(FailEmailTransport::new(
        SendErrorClass::Permanent,
        "bad",
    )));
    let id = h.delivery().await;
    h.run_deliver(&id).await;
    assert_eq!(h.row(&id).await.status, "failed");
    assert_eq!(h.row(&id).await.attempts, 1);

    let h = Harness::with_email(Arc::new(FailEmailTransport::new(
        SendErrorClass::Transient,
        "5xx",
    )));
    let id = h.delivery().await;
    let before = now();
    h.run_deliver(&id).await;
    let r = h.row(&id).await;
    assert_eq!(r.status, "pending");
    assert!(r.next_attempt_at.unwrap() > before);

    let h = Harness::with_email(Arc::new(RateLimitedEmailTransport {
        retry_after_secs: 30,
    }));
    let id = h.delivery().await;
    let before = now();
    h.run_deliver(&id).await;
    assert!(h.row(&id).await.next_attempt_at.unwrap() >= before + 30);
}

#[tokio::test]
async fn unconfigured_email_fails_disabled() {
    let h = Harness::with_email(Arc::new(LogEmailTransport));
    let id = h.delivery().await;
    h.run_deliver(&id).await;
    let r = h.row(&id).await;
    assert_eq!(r.status, "failed");
    assert_eq!(r.error_class.as_deref(), Some("disabled"));
}

#[tokio::test]
async fn duplicate_job_and_crashed_lease() {
    let h = Harness::counting();
    let id = h.delivery().await;
    h.run_deliver(&id).await;
    h.run_deliver(&id).await;
    assert_eq!(h.sent_count(), 1);
    let id2 = h.claimed_then_crashed().await;
    h.run_redispatch().await;
    assert_eq!(h.row(&id2).await.status, "uncertain");
    assert_eq!(h.row(&id2).await.error_class.as_deref(), Some("unknown"));
}

#[tokio::test]
async fn manual_retry_resets_uncertain() {
    let h = Harness::with_email(Arc::new(FailEmailTransport::new(
        SendErrorClass::UnknownOutcome,
        "timeout",
    )));
    let id = h.delivery().await;
    h.run_deliver(&id).await;
    assert_eq!(h.row(&id).await.status, "uncertain");
    h.retry(&id).await.unwrap();
    assert_eq!(h.row(&id).await.status, "pending");
    assert_eq!(h.row(&id).await.attempts, 0);
}

use forge_module_messaging::*;
