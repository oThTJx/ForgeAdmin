//! Campaign state machine: preview, idempotency, scope, chunked fan-out, cancel.

mod support;

use forge_kernel::core::{ActorKind, IdempotencyKey, Identity, ModuleContext, TenantId};
use forge_module_messaging::{
    require_audience_scope, CampaignListFilter, EmptyRecipientDirectory,
    InboxFilter, InboxStore, MemoryCampaignStore, MemoryInboxStore, MemorySuppressionStore,
    MessagingService, RealtimeHub, StaticAudienceResolver,
};
use forge_module_messaging_api::{
    Audience, CampaignRequest, Channel, MessageCategory, MessagePublisher, Recipient,
};
use std::sync::Arc;

fn ctx(user: &str) -> ModuleContext {
    ModuleContext {
        identity: Identity {
            user_id: Some(user.into()),
            entry: None,
            attrs: Default::default(),
            perm_version: 1,
        },
        tenant: Some(TenantId::new("default").expect("valid tenant")),
        trace_id: "test".into(),
        actor: ActorKind::User,
    }
}

fn service(
    user_ids: Vec<String>,
) -> (
    Arc<MessagingService>,
    Arc<MemoryCampaignStore>,
    Arc<MemoryInboxStore>,
) {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let audience = Arc::new(StaticAudienceResolver {
        all_user_ids: user_ids,
    });
    let hub = Arc::new(RealtimeHub::new());
    let svc = Arc::new(MessagingService::from_parts(
        inbox.clone(),
        campaigns.clone(),
        audience,
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MemorySuppressionStore::new()),
        hub,
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    ));
    (svc, campaigns, inbox)
}

fn req(audience: Audience) -> CampaignRequest {
    CampaignRequest {
        title: "Hello".into(),
        body: "World".into(),
        level: "info".into(),
        link: None,
        category: None,
        audience,
        channels: vec![Channel::InApp],
        draft_id: None,
        locale: None,
        sms_template_key: None,
        sms_params: Default::default(),
    }
}

#[tokio::test]
async fn preview_returns_count_and_sample() {
    let users: Vec<_> = (0..25).map(|i| format!("u{i}")).collect();
    let (svc, _, _) = service(users.clone());
    let preview = svc
        .preview_campaign(&ctx("admin"), &req(Audience::All))
        .await
        .unwrap();
    assert_eq!(preview.count, 25);
    assert_eq!(preview.sample.len(), 10);
    assert_eq!(preview.sample[0], "u0");
}

#[tokio::test]
async fn double_send_same_key_returns_same_campaign() {
    let (svc, campaigns, inbox) = service(vec!["a".into(), "b".into()]);
    let key = IdempotencyKey::new("campaign-key-aaaa-bbbb-cccc").unwrap();
    let id1 = svc
        .publish_campaign(&ctx("admin"), &key, req(Audience::All))
        .await
        .unwrap();
    let id2 = svc
        .publish_campaign(&ctx("admin"), &key, req(Audience::All))
        .await
        .unwrap();
    assert_eq!(id1, id2);
    let (_, total) = campaigns
        .list_campaigns(CampaignListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(total, 1);
    // Fan-out must not run twice.
    let (page, _, _) = inbox
        .page(&Recipient::operator("a"), InboxFilter::page(0, 20))
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
}

#[tokio::test]
async fn double_send_same_key_different_payload_conflicts() {
    let (svc, _, _) = service(vec!["a".into()]);
    let key = IdempotencyKey::new("campaign-key-diff-payload").unwrap();
    svc.publish_campaign(&ctx("admin"), &key, req(Audience::All))
        .await
        .unwrap();
    let mut other = req(Audience::All);
    other.title = "Other".into();
    let err = svc
        .publish_campaign(&ctx("admin"), &key, other)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Idempotency-Key") || err.to_string().contains("conflict"));
}

#[tokio::test]
async fn draft_preview_send_cancel_flow() {
    let (svc, campaigns, _) = service(vec!["a".into(), "b".into()]);
    let draft_id = svc
        .save_draft(&ctx("admin"), req(Audience::All))
        .await
        .unwrap();
    let draft = campaigns.get_campaign(&draft_id).await.unwrap().unwrap();
    assert_eq!(draft.status, "draft");

    let preview = svc
        .preview_campaign(&ctx("admin"), &req(Audience::All))
        .await
        .unwrap();
    assert_eq!(preview.count, 2);

    // Cancel while draft.
    svc.cancel_campaign(&ctx("admin"), &draft_id).await.unwrap();
    let cancelled = campaigns.get_campaign(&draft_id).await.unwrap().unwrap();
    assert_eq!(cancelled.status, "cancelled");

    let err = svc
        .cancel_campaign(&ctx("admin"), &draft_id)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("cannot cancel") || err.to_string().contains("conflict"));
}

#[tokio::test]
async fn send_draft_transitions_to_sent() {
    let (svc, campaigns, inbox) = service(vec!["a".into()]);
    let draft_id = svc
        .save_draft(&ctx("admin"), req(Audience::All))
        .await
        .unwrap();
    let mut send = req(Audience::All);
    send.draft_id = Some(draft_id.clone());
    let key = IdempotencyKey::new("send-draft-key-00000001").unwrap();
    let id = svc
        .publish_campaign(&ctx("admin"), &key, send)
        .await
        .unwrap();
    assert_eq!(id, draft_id);
    let camp = campaigns.get_campaign(&id).await.unwrap().unwrap();
    assert_eq!(camp.status, "sent");
    assert!(camp.idempotency_key.is_some());
    let (page, _, _) = inbox
        .page(&Recipient::operator("a"), InboxFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
}

#[tokio::test]
async fn chunked_fan_out_covers_large_audience() {
    let n = 103;
    let users: Vec<_> = (0..n).map(|i| format!("u{i}")).collect();
    let (svc, campaigns, inbox) = service(users);
    let key = IdempotencyKey::new("chunked-fanout-key-000001").unwrap();
    let id = svc
        .publish_campaign(&ctx("admin"), &key, req(Audience::All))
        .await
        .unwrap();
    let camp = campaigns.get_campaign(&id).await.unwrap().unwrap();
    assert_eq!(camp.status, "sent");
    let (page, total, _) = inbox
        .page(&Recipient::operator("u0"), InboxFilter::page(0, 5))
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    // Spot-check last user also received.
    let (last, _, _) = inbox
        .page(
            &Recipient::operator(format!("u{}", n - 1)),
            InboxFilter::page(0, 5),
        )
        .await
        .unwrap();
    assert_eq!(last.len(), 1);
    let _ = total;
}

#[tokio::test]
async fn resaving_draft_updates_in_place() {
    let (svc, campaigns, _) = service(vec!["a".into()]);
    let id = svc
        .save_draft(&ctx("admin"), req(Audience::All))
        .await
        .unwrap();
    let mut edited = req(Audience::All);
    edited.title = "Edited".into();
    edited.category = Some(MessageCategory::Biz);
    edited.draft_id = Some(id.clone());
    let again = svc.save_draft(&ctx("admin"), edited).await.unwrap();
    assert_eq!(again, id);
    let row = campaigns.get_campaign(&id).await.unwrap().unwrap();
    assert_eq!(row.title, "Edited");
    assert_eq!(row.category, "biz");
    let (_, total) = campaigns
        .list_campaigns(CampaignListFilter::page(0, 10))
        .await
        .unwrap();
    assert_eq!(total, 1);
}

#[tokio::test]
async fn campaign_category_lands_in_inbox_and_list_filters() {
    let (svc, campaigns, inbox) = service(vec!["a".into()]);
    let mut ops = req(Audience::All);
    ops.title = "Maintenance window".into();
    ops.category = Some(MessageCategory::Ops);
    let key = IdempotencyKey::new("campaign-category-ops-0001").unwrap();
    let ops_id = svc
        .publish_campaign(&ctx("admin"), &key, ops)
        .await
        .unwrap();
    let draft_id = svc
        .save_draft(&ctx("admin"), req(Audience::All))
        .await
        .unwrap();

    let camp = campaigns.get_campaign(&ops_id).await.unwrap().unwrap();
    assert_eq!(camp.category, "ops");
    let (rows, total, _) = inbox
        .page(
            &Recipient::operator("a"),
            InboxFilter::page(0, 10).with_category("ops"),
        )
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(rows.len(), 1);

    let (drafts, total) = campaigns
        .list_campaigns(CampaignListFilter::page(0, 10).with_status("draft"))
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(drafts[0].id, draft_id);

    let (found, total) = campaigns
        .list_campaigns(CampaignListFilter::page(0, 10).with_search("maintenance"))
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(found[0].id, ops_id);
}

#[test]
fn scope_all_and_dept_enforced() {
    use forge_auth::{CurrentUser, UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;
    use forge_web_axum::WebError;

    fn user_with(perms: &[&str]) -> CurrentUser {
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: "x".into(),
                status: UserStatus::Active,
                permissions: perms.iter().map(|s| (*s).to_string()).collect(),
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
            
                is_super_admin: false,},
            identity: Identity {
                user_id: Some("u1".into()),
                entry: None,
                attrs: AttrMap::new(),
                perm_version: 1,
            },
        
            tenant: forge_auth::TenantBinding::single_default(),
        product_id: None,
            effective_permissions: None,
        }
    }

    // Without scope.all, Audience::All is denied.
    let denied = require_audience_scope(&user_with(&["messaging.campaign.send"]), &Audience::All);
    assert!(matches!(denied, Err(WebError::Forbidden(_))));

    assert!(require_audience_scope(
        &user_with(&["messaging.campaign.send", "messaging.campaign.audience_all"]),
        &Audience::All
    )
    .is_ok());

    // Depts need dept or all.
    let depts = Audience::Depts {
        ids: vec!["d1".into()],
    };
    assert!(matches!(
        require_audience_scope(&user_with(&["messaging.campaign.send"]), &depts),
        Err(WebError::Forbidden(_))
    ));
    assert!(require_audience_scope(
        &user_with(&[
            "messaging.campaign.send",
            "messaging.campaign.audience_dept"
        ]),
        &depts
    )
    .is_ok());

    // Users audience needs no extra scope.
    assert!(require_audience_scope(
        &user_with(&["messaging.campaign.send"]),
        &Audience::Users {
            ids: vec!["a".into()]
        }
    )
    .is_ok());
}

use forge_module_messaging::*;
