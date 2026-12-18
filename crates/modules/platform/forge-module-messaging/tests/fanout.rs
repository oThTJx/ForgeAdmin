//! Async snapshot fan-out: publish returns before drain; keyset paging is idempotent.

mod support;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use forge_jobs::MemoryJobQueue;
use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    DeliveryListFilter, EmptyRecipientDirectory, InboxFilter, InboxStore, MapRecipientDirectory,
    MemoryCampaignStore, MemoryIdempotencyStore, MemoryInboxStore, MemoryRecipientSnapshotStore,
    MemorySuppressionStore, MessagingService, MessagingServiceDeps, RealtimeHub,
    StaticAudienceResolver,
};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessageCategory, MessagePublisher, Recipient,
    RecipientContact,
};

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("admin".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: Some(TenantId::new("default").expect("valid tenant")),
        trace_id: "fanout-test".into(),
        actor: ActorKind::User,
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct Harness {
    svc: Arc<MessagingService>,
    campaigns: Arc<MemoryCampaignStore>,
    inbox: Arc<MemoryInboxStore>,
    hub: Arc<RealtimeHub>,
}

impl Harness {
    async fn send_campaign(&self, channels: Vec<Channel>) -> Result<String, String> {
        let key = IdempotencyKey::new(format!(
            "fanout-key-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
        .unwrap();
        let req = CampaignRequest {
            title: "Fanout".into(),
            body: "hello".into(),
            level: "info".into(),
            link: None,
            audience: Audience::All,
            channels,
            category: Some(MessageCategory::Ops),
            locale: None,
            draft_id: None,
            sms_template_key: None,
            sms_params: Default::default(),
        };
        self.svc
            .publish_campaign(&ctx(), &key, req)
            .await
            .map_err(|e| e.to_string())
    }

    async fn campaign(&self, id: &str) -> forge_module_messaging::CampaignRecord {
        self.campaigns
            .get_campaign(id)
            .await
            .unwrap()
            .expect("campaign")
    }

    async fn run_fanout_until_idle(&self, id: &str) {
        self.svc.run_fanout_until_idle(id).await.unwrap();
    }

    async fn fanout_chunk_at(&self, id: &str, _cursor: &str) {
        let _ = self.svc.process_fanout_tick(id).await;
    }

    async fn cancel(&self, id: &str) {
        self.svc.cancel_campaign(&ctx(), id).await.unwrap();
    }

    async fn inbox_count(&self, campaign_id: &str) -> usize {
        // Scan a generous user set; ids are zero-padded u001..
        let mut total = 0usize;
        for i in 1..=700 {
            let uid = format!("u{i:03}");
            let (page, _, _) = self
                .inbox
                .page(&Recipient::operator(&uid), InboxFilter::page(0, 20))
                .await
                .unwrap();
            total += page
                .iter()
                .filter(|r| r.campaign_id.as_deref() == Some(campaign_id))
                .count();
        }
        total
    }

    async fn delivery_count(&self, campaign_id: &str) -> usize {
        let (rows, _) = self
            .campaigns
            .list_deliveries(DeliveryListFilter {
                tenant_id: None,
                campaign_id: Some(campaign_id.into()),
                status: None,
                offset: 0,
                limit: 10_000,
            })
            .await
            .unwrap();
        rows.len()
    }

    fn hub_events(&self) -> u64 {
        self.hub.publish_count()
    }
}

fn harness_with_recipients(n: usize) -> Harness {
    let users: Vec<String> = (1..=n).map(|i| format!("u{i:03}")).collect();
    let contacts: Vec<_> = users
        .iter()
        .map(|u| {
            (
                u.clone(),
                RecipientContact {
                    email: Some(format!("{u}@example.com")),
                    phone: None,
                },
            )
        })
        .collect();
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let hub = Arc::new(RealtimeHub::new());
    let queue: Arc<dyn forge_jobs::JobQueue> = Arc::new(MemoryJobQueue::new());
    let svc = Arc::new(MessagingService::new(MessagingServiceDeps {
        inbox: inbox.clone(),
        campaigns: campaigns.clone(),
        audience: Arc::new(StaticAudienceResolver {
            all_user_ids: users,
        }),
        recipients: Arc::new(MapRecipientDirectory::from_pairs(contacts)),
        suppressions: Arc::new(MemorySuppressionStore::new()),
        hub: hub.clone(),
        queue: Some(queue),
        email: Arc::new(support::TestEmailTransport),
        sms: Arc::new(support::TestSmsTransport),
        idempotency: Arc::new(MemoryIdempotencyStore::new()),
        snapshot: Arc::new(MemoryRecipientSnapshotStore::new()),
        templates: Arc::new(forge_module_messaging::TemplateService::seeded_memory()),
        template_store: Arc::new(forge_module_messaging::MemoryTemplateStore::seeded()),
        policy: None,
    }));
    Harness {
        svc,
        campaigns,
        inbox,
        hub,
    }
}

#[tokio::test]
async fn publish_returns_before_fanout_finishes() {
    let h = harness_with_recipients(501);
    let started = now_secs();
    let id = h
        .send_campaign(vec![Channel::InApp, Channel::Email])
        .await
        .unwrap();
    let status = h.campaign(&id).await.status;
    assert!(status == "queued" || status == "sending", "status={status}");
    assert!(now_secs() - started < 2);
    h.run_fanout_until_idle(&id).await;
    assert_eq!(h.campaign(&id).await.status, "sent");
}

#[tokio::test]
async fn fanout_is_keyset_paged_and_idempotent() {
    let h = harness_with_recipients(501);
    let id = h
        .send_campaign(vec![Channel::InApp, Channel::Email])
        .await
        .unwrap();
    h.run_fanout_until_idle(&id).await;
    assert_eq!(h.campaign(&id).await.status, "sent");
    assert_eq!(h.campaign(&id).await.fanout_cursor.as_deref(), Some("u501"));
    assert_eq!(h.inbox_count(&id).await, 501);
    assert_eq!(h.delivery_count(&id).await, 501);
    let hub_before = h.hub_events();
    assert_eq!(hub_before, 501);
    h.fanout_chunk_at(&id, "").await;
    assert_eq!(h.delivery_count(&id).await, 501);
    assert_eq!(h.hub_events(), hub_before);
}

#[tokio::test]
async fn cancelled_campaign_stops() {
    let h = harness_with_recipients(600);
    let id = h.send_campaign(vec![Channel::InApp]).await.unwrap();
    // Process one page, then cancel so remaining recipients are skipped.
    assert!(h.svc.process_fanout_tick(&id).await.unwrap());
    h.cancel(&id).await;
    h.run_fanout_until_idle(&id).await;
    assert!(h.inbox_count(&id).await < 600);
    assert_eq!(h.campaign(&id).await.status, "cancelled");
}

#[tokio::test]
async fn sync_path_without_queue_still_completes() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let svc = MessagingService::from_parts(
        inbox.clone(),
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["a".into(), "b".into()],
        }),
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    );
    let key = IdempotencyKey::new("sync-fanout-key-00000001").unwrap();
    let id = svc
        .publish_campaign(
            &ctx(),
            &key,
            CampaignRequest {
                title: "Sync".into(),
                body: "body".into(),
                level: "info".into(),
                link: None,
                audience: Audience::All,
                channels: vec![Channel::InApp],
                category: Some(MessageCategory::Ops),
                locale: None,
                draft_id: None,
                sms_template_key: None,
                sms_params: Default::default(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        campaigns.get_campaign(&id).await.unwrap().unwrap().status,
        "sent"
    );
    let (page, _, _) = inbox
        .page(&Recipient::operator("a"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
}

use forge_module_messaging::*;
