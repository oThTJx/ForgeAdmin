//! Marketing SMS mapping, opt-out modes, and per-recipient link params.

mod support;

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};

use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext};
use forge_module_messaging::{
    CampaignStore, DeliveryListFilter, MapRecipientDirectory, MemoryCampaignStore,
    MemoryIdempotencyStore, MemoryInboxStore, MemoryOptoutStore, MemoryRecipientSnapshotStore,
    MemorySuppressionStore, MemoryTemplateStore, MessagingPolicy, MessagingService,
    MessagingServiceDeps, RealtimeHub, StaticAudienceResolver, TemplateService, TemplateStore,
    UnsubscribeSigner,
};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, DeliveryReceipt, MessageCategory, MessageIntent,
    MessageLocale, MessagePublisher, MessageTemplate, RecipientContact, SendFuture, SenderInfo,
    SmsMessage, SmsOptOut, SmsTemplateMapping, SmsTransport,
};

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("admin".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: None,
        trace_id: "sms-marketing".into(),
        actor: ActorKind::User,
    }
}

struct CapturingSms {
    sent: Mutex<Vec<SmsMessage>>,
}

impl CapturingSms {
    fn new() -> Self {
        Self {
            sent: Mutex::new(Vec::new()),
        }
    }

    fn last_params(&self) -> Vec<(String, String)> {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last()
            .map(|m| m.params.clone())
            .unwrap_or_default()
    }

    fn all_params_first(&self) -> Vec<String> {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|m| m.params.first().map(|(_, v)| v.clone()))
            .collect()
    }
}

impl SmsTransport for CapturingSms {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("capture")
    }

    fn send_message<'a>(&'a self, message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt> {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(message.clone());
        Box::pin(async { Ok(DeliveryReceipt::accepted(Some("sms-1".into()))) })
    }
}

fn mapping(opt_out: Option<SmsOptOut>) -> SmsTemplateMapping {
    SmsTemplateMapping {
        provider_key: "aliyun_sms".into(),
        template_code: "SMS_BROADCAST".into(),
        param_keys: vec!["content".into()],
        opt_out,
    }
}

fn sms_template(key: &str, map: Option<SmsTemplateMapping>) -> MessageTemplate {
    MessageTemplate {
        id: format!("tpl-{key}"),
        template_key: key.into(),
        channel: Channel::Sms,
        locale: MessageLocale::Zh,
        category: MessageCategory::Announce,
        intent: MessageIntent::Marketing,
        subject: None,
        text_body: "{{body}}".into(),
        html_body: None,
        variables: vec!["body".into()],
        sms_mapping: map,
        enabled: true,
        version: 1,
    }
}

struct Harness {
    svc: MessagingService,
    campaigns: Arc<MemoryCampaignStore>,
    templates: Arc<MemoryTemplateStore>,
    sms: Arc<CapturingSms>,
}

impl Harness {
    fn harness() -> Self {
        let campaigns = Arc::new(MemoryCampaignStore::new());
        let templates = Arc::new(MemoryTemplateStore::seeded());
        let sms = Arc::new(CapturingSms::new());
        let signer = UnsubscribeSigner::new([9u8; 32], "https://app.test".into());
        // 2024-01-01 12:00 Asia/Shanghai - inside the marketing SMS window.
        let mut policy = MessagingPolicy::new(
            Some(Arc::new(signer)),
            Arc::new(MemoryOptoutStore::new()),
        );
        policy.now_override = Some(1_704_088_800);
        let policy = Arc::new(policy);
        let svc = MessagingService::new(MessagingServiceDeps {
            inbox: Arc::new(MemoryInboxStore::new()),
            campaigns: campaigns.clone(),
            audience: Arc::new(StaticAudienceResolver {
                all_user_ids: vec!["u1".into(), "u2".into()],
            }),
            recipients: Arc::new(MapRecipientDirectory::from_pairs([
                (
                    "u1",
                    RecipientContact {
                        email: Some("u1@example.com".into()),
                        phone: Some("+8613900000001".into()),
                    },
                ),
                (
                    "u2",
                    RecipientContact {
                        email: Some("u2@example.com".into()),
                        phone: Some("+8613900000002".into()),
                    },
                ),
            ])),
            suppressions: Arc::new(MemorySuppressionStore::new()),
            hub: Arc::new(RealtimeHub::new()),
            queue: None,
            email: Arc::new(support::TestEmailTransport),
            sms: sms.clone(),
            idempotency: Arc::new(MemoryIdempotencyStore::new()),
            snapshot: Arc::new(MemoryRecipientSnapshotStore::new()),
            templates: Arc::new(TemplateService::new(templates.clone())),
            template_store: templates.clone(),
            policy: Some(policy),
            member_audience: None,
        });
        Self {
            svc,
            campaigns,
            templates,
            sms,
        }
    }

    async fn upsert(&self, template: MessageTemplate) {
        self.templates.upsert(template).await.unwrap();
    }

    async fn send_sms(&self, req: CampaignRequest) -> Result<String, String> {
        let key = IdempotencyKey::new(format!("sms-mkt-{}", uuid_lite())).unwrap();
        self.svc
            .publish_campaign(&ctx(), &key, req)
            .await
            .map_err(|e| e.to_string())
    }

    async fn run_all(&self, campaign_id: &str) {
        let (rows, _) = self
            .campaigns
            .list_deliveries(DeliveryListFilter {
                campaign_id: Some(campaign_id.into()),
                ..DeliveryListFilter::page(0, 50)
            })
            .await
            .unwrap();
        for row in rows {
            if row.status == "pending" {
                self.svc.deliver_once(&row.id).await.unwrap();
            }
        }
    }

    async fn row_by_campaign(&self, campaign_id: &str) -> forge_module_messaging::DeliveryRecord {
        let (rows, _) = self
            .campaigns
            .list_deliveries(DeliveryListFilter {
                campaign_id: Some(campaign_id.into()),
                ..DeliveryListFilter::page(0, 10)
            })
            .await
            .unwrap();
        rows.into_iter().next().expect("delivery row")
    }

    async fn payloads(&self, campaign_id: &str) -> Vec<serde_json::Value> {
        let (rows, _) = self
            .campaigns
            .list_deliveries(DeliveryListFilter {
                campaign_id: Some(campaign_id.into()),
                ..DeliveryListFilter::page(0, 50)
            })
            .await
            .unwrap();
        rows.into_iter()
            .filter_map(|r| r.payload_json)
            .collect()
    }

    fn last_params(&self) -> Vec<(String, String)> {
        self.sms.last_params()
    }
}

fn uuid_lite() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_else(|_| "0".into())
}

fn no_mapping() -> CampaignRequest {
    CampaignRequest {
        title: "Promo".into(),
        body: "Hello".into(),
        level: "info".into(),
        link: None,
        category: Some(MessageCategory::Announce),
        audience: Audience::Users {
            ids: vec!["u1".into()],
        },
        channels: vec![Channel::Sms],
        draft_id: None,
        locale: Some(MessageLocale::Zh),
        sms_template_key: Some("sms.no_mapping".into()),
        sms_params: BTreeMap::new(),
    }
}

fn no_opt_out() -> CampaignRequest {
    CampaignRequest {
        title: "Promo".into(),
        body: "Hello".into(),
        level: "info".into(),
        link: None,
        category: Some(MessageCategory::Announce),
        audience: Audience::Users {
            ids: vec!["u1".into()],
        },
        channels: vec![Channel::Sms],
        draft_id: None,
        locale: Some(MessageLocale::Zh),
        sms_template_key: Some("sms.no_opt_out".into()),
        sms_params: BTreeMap::from([("content".into(), "x".into())]),
    }
}

fn valid_keyword() -> CampaignRequest {
    CampaignRequest {
        title: "Promo".into(),
        body: "Hello fans".into(),
        level: "info".into(),
        link: None,
        category: Some(MessageCategory::Announce),
        audience: Audience::Users {
            ids: vec!["u1".into()],
        },
        channels: vec![Channel::Sms],
        draft_id: None,
        locale: Some(MessageLocale::Zh),
        sms_template_key: Some("sms.keyword".into()),
        sms_params: BTreeMap::from([("content".into(), "Hello fans".into())]),
    }
}

fn valid_link() -> CampaignRequest {
    CampaignRequest {
        title: "Promo".into(),
        body: "Hello fans".into(),
        level: "info".into(),
        link: None,
        category: Some(MessageCategory::Announce),
        audience: Audience::Users {
            ids: vec!["u1".into(), "u2".into()],
        },
        channels: vec![Channel::Sms],
        draft_id: None,
        locale: Some(MessageLocale::Zh),
        sms_template_key: Some("sms.link".into()),
        sms_params: BTreeMap::from([("content".into(), "Hello fans".into())]),
    }
}

#[tokio::test]
async fn marketing_sms_requires_mapping_and_optout_mode() {
    let h = Harness::harness();
    h.upsert(sms_template("sms.no_mapping", None)).await;
    h.upsert(sms_template(
        "sms.no_opt_out",
        Some(mapping(None)),
    ))
    .await;
    h.upsert(sms_template(
        "sms.keyword",
        Some(mapping(Some(SmsOptOut::CarrierKeyword))),
    ))
    .await;
    h.upsert(sms_template(
        "sms.link",
        Some(mapping(Some(SmsOptOut::Link {
            param_key: "content".into(),
        }))),
    ))
    .await;

    assert!(h
        .send_sms(no_mapping())
        .await
        .unwrap_err()
        .to_string()
        .contains("mapping"));
    assert!(h
        .send_sms(no_opt_out())
        .await
        .unwrap_err()
        .to_string()
        .contains("opt_out"));
    assert!(h
        .send_sms(valid_keyword())
        .await
        .unwrap_err()
        .to_string()
        .contains("product gap"));

    let id = h.send_sms(valid_link()).await.unwrap();
    h.run_all(&id).await;
    let row = h.row_by_campaign(&id).await;
    assert_eq!(
        row.status, "sent",
        "error={:?} class={:?} address={:?} payload={:?}",
        row.error, row.error_class, row.address, row.payload_json
    );
}

#[tokio::test]
async fn link_mode_injects_per_recipient_url() {
    let h = Harness::harness();
    h.upsert(sms_template(
        "sms.link",
        Some(mapping(Some(SmsOptOut::Link {
            param_key: "content".into(),
        }))),
    ))
    .await;

    let id = h.send_sms(valid_link()).await.unwrap();
    h.run_all(&id).await;
    let tokens: Vec<String> = h
        .payloads(&id)
        .await
        .into_iter()
        .map(|p| {
            p["sms"]["params"][0]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    assert_eq!(tokens.len(), tokens.iter().collect::<HashSet<_>>().len());
    assert_eq!(tokens.len(), 2);
    // Captured send params should also be unique per recipient.
    let sent = h.sms.all_params_first();
    assert_eq!(sent.len(), sent.iter().collect::<HashSet<_>>().len());
}

#[tokio::test]
async fn marketing_email_delivery_body_does_not_store_the_signed_url() {
    let h = Harness::harness();
    let request = CampaignRequest {
        title: "春季促销".into(),
        body: "仅限今天".into(),
        level: "info".into(),
        link: None,
        category: Some(MessageCategory::Announce),
        audience: Audience::All,
        channels: vec![Channel::Email],
        draft_id: None,
        locale: None,
        sms_template_key: None,
        sms_params: BTreeMap::new(),
    };
    let key = IdempotencyKey::new("mkt-email-body-000001").unwrap();
    let id = h.svc.publish_campaign(&ctx(), &key, request).await.unwrap();
    h.run_all(&id).await;

    let (rows, _) = h
        .campaigns
        .list_deliveries(DeliveryListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        let body = row.body.as_deref().unwrap_or_default();
        assert!(
            !body.contains("token=") && !body.contains("app.test"),
            "delivery body must not carry a signed unsubscribe URL: {body}"
        );
        assert_eq!(body, "仅限今天");
    }
}
