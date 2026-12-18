//! Template rendering, seeds, and fan-out payload coverage.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use forge_jobs::MemoryJobQueue;
use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    campaign_email_payload, render_template, seed_templates, CampaignRecord, 
    DeliveryListFilter, MapRecipientDirectory, MemoryCampaignStore, MemoryIdempotencyStore,
    MemoryInboxStore, MemoryRecipientSnapshotStore, MemorySuppressionStore, MemoryTemplateStore,
    MessagingService, MessagingServiceDeps, RealtimeHub, StaticAudienceResolver, TemplateService,
};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessageCategory, MessageIntent, MessageLocale,
    MessagePublisher, MessageTemplate, RecipientContact,
};

fn template(channel: Channel, subject: &str, html: &str) -> MessageTemplate {
    MessageTemplate {
        tenant_id: "default".into(),
        id: "t1".into(),
        template_key: "notification.generic".into(),
        channel,
        locale: MessageLocale::Zh,
        category: MessageCategory::Ops,
        intent: MessageIntent::Transactional,
        subject: Some(subject.into()),
        text_body: subject.into(),
        html_body: Some(html.into()),
        variables: vec!["name".into()],
        sms_mapping: None,
        enabled: true,
        version: 1,
    }
}

fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn campaign(category: MessageCategory, title: &str, body: &str) -> CampaignRecord {
    CampaignRecord {
        tenant_id: "default".into(),
        id: "c1".into(),
        title: title.into(),
        body: body.into(),
        level: "info".into(),
        link: None,
        audience_kind: "all".into(),
        audience_json: serde_json::json!({}),
        channels_json: serde_json::json!(["email"]),
        status: "sending".into(),
        created_by: None,
        created_at_unix: 1,
        sent_at_unix: None,
        recipient_kind: "operator".into(),
        category: category.as_str().into(),
        idempotency_key: None,
        locale: "zh".into(),
        fanout_cursor: None,
        snapshot_frozen: false,
        fanout_attempts: 0,
        fanout_updated_at: None,
        sms_template_key: None,
        sms_params_json: serde_json::json!({}),
    }
}

#[test]
fn subject_is_plain_html_is_escaped() {
    let t = template(Channel::Email, "Hi {{name}}", "<p>{{name}}</p>");
    let out = render_template(&t, &vars(&[("name", "<b>x</b>")])).unwrap();
    assert_eq!(out.subject.as_deref(), Some("Hi <b>x</b>"));
    assert_eq!(out.html.as_deref(), Some("<p>&lt;b&gt;x&lt;/b&gt;</p>"));
}

#[test]
fn missing_and_oversize_fail() {
    let t = template(Channel::Email, "Hi {{name}}", "<p>{{name}}</p>");
    assert!(render_template(&t, &vars(&[])).is_err());
    assert!(render_template(&t, &vars(&[("name", &"x".repeat(70_000))])).is_err());
}

#[test]
fn seeds_cover_intents() {
    let s = seed_templates();
    assert_eq!(s.iter().filter(|t| t.channel == Channel::Email).count(), 6);
    assert!(s
        .iter()
        .any(|t| t.channel == Channel::Sms && t.intent == MessageIntent::Marketing));
}

#[test]
fn transactional_campaign_email_renders() {
    let c = campaign(MessageCategory::Ops, "维护通知", "今晚 22:00 维护");
    let r = campaign_email_payload(&c, &MemoryTemplateStore::seeded()).unwrap();
    assert!(r.text.contains("今晚 22:00 维护"));
}

fn ctx() -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some("admin".into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: Some(TenantId::new("default").expect("tenant")),
        trace_id: "templates".into(),
        actor: ActorKind::User,
    }
}

#[tokio::test]
async fn fanout_stores_rendered_payload() {
    let users = vec!["u001".to_string()];
    let contacts = [(
        "u001".to_string(),
        RecipientContact {
            email: Some("u001@example.com".into()),
            phone: None,
        },
    )];
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let queue: Arc<dyn forge_jobs::JobQueue> = Arc::new(MemoryJobQueue::new());
    let svc = Arc::new(MessagingService::new(MessagingServiceDeps {
        inbox: Arc::new(MemoryInboxStore::new()),
        campaigns: campaigns.clone(),
        audience: Arc::new(StaticAudienceResolver {
            all_user_ids: users,
        }),
        recipients: Arc::new(MapRecipientDirectory::from_pairs(contacts)),
        suppressions: Arc::new(MemorySuppressionStore::new()),
        hub: Arc::new(RealtimeHub::new()),
        queue: Some(queue),
        email: Arc::new(support::TestEmailTransport),
        sms: Arc::new(support::TestSmsTransport),
        idempotency: Arc::new(MemoryIdempotencyStore::new()),
        snapshot: Arc::new(MemoryRecipientSnapshotStore::new()),
        templates: Arc::new(TemplateService::seeded_memory()),
        template_store: Arc::new(forge_module_messaging::MemoryTemplateStore::seeded()),
        policy: None,
    }));
    let key = IdempotencyKey::new("template-fanout-key-0001").unwrap();
    let id = svc
        .publish_campaign(
            &ctx(),
            &key,
            CampaignRequest {
                title: "维护通知".into(),
                body: "今晚 22:00 维护".into(),
                level: "info".into(),
                link: None,
                audience: Audience::All,
                channels: vec![Channel::Email],
                category: Some(MessageCategory::Ops),
                locale: None,
                draft_id: None,
                sms_template_key: None,
                sms_params: Default::default(),
            },
        )
        .await
        .unwrap();
    svc.run_fanout_until_idle(&id).await.unwrap();
    let (rows, _) = campaigns
        .list_deliveries(DeliveryListFilter {
            tenant_id: None,
            campaign_id: Some(id),
            status: None,
            offset: 0,
            limit: 10,
        })
        .await
        .unwrap();
    let payload = rows[0].payload_json.as_ref().expect("payload");
    assert!(!payload["email"]["text"].as_str().unwrap().is_empty());
    assert!(payload.get("token").is_none());
}

use forge_module_messaging::*;
