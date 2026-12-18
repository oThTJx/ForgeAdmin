//! HTTP-level behavior for destructive/retry messaging routes.

mod support;

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use forge_admin_runtime::{AuditSink, MemoryAuditLog, SharedAudit};
use forge_auth::{AuthSession, CurrentUser, SessionRecord, UserAccount, UserStatus};
use forge_kernel::core::{AttrMap, Identity};
use forge_module_messaging::{
    messaging_protected_routes, CampaignRecord, DeliveryRecord, EmptyRecipientDirectory,
    InboxRecord, InboxStore, MemoryCampaignStore, MemoryInboxStore, MemoryOptoutStore,
    MemorySuppressionStore, MessagingHttpState, MessagingService, RealtimeHub,
    StaticAudienceResolver, TemplateService, TestSendLimiter,
};
use forge_module_messaging_api::{MessagePublisher, Recipient};
use serde_json::{json, Value};
use tower::ServiceExt;

fn user_with(perms: &[&str]) -> CurrentUser {
    let mut attrs = AttrMap::new();
    attrs.insert("email", "ops@example.com");
    CurrentUser {
        session_id: "s1".into(),
        user: UserAccount {
            id: "u1".into(),
            username: "u1".into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: perms.iter().map(|s| (*s).to_string()).collect(),
            perm_version: 1,
            deleted: false,
            attrs: attrs.clone(),
            allowed_entries: vec![],
            locale: "en-US".into(),

            is_super_admin: false,
        },
        identity: Identity {
            user_id: Some("u1".into()),
            entry: None,
            attrs,
            perm_version: 1,
        },

        tenant: forge_auth::TenantBinding::single_default(),
        product_id: None,
        effective_permissions: None,
    }
}

fn auth_session(user: &CurrentUser) -> AuthSession {
    AuthSession {
        session: SessionRecord::build(
            user.session_id.clone(),
            user.user.id.clone(),
            user.user.permissions.clone(),
            user.user.perm_version,
            None,
            0,
            None,
            user.tenant.clone(),
            user.product_id.clone(),
        )
        .expect("valid session"),
        user: user.user.clone(),
        identity: user.identity.clone(),
    }
}

struct Harness {
    inbox: Arc<MemoryInboxStore>,
    campaigns: Arc<MemoryCampaignStore>,
    audit: Arc<MemoryAuditLog>,
    template_store: Arc<dyn forge_module_messaging::TemplateStore>,
    router: axum::Router,
}

fn harness() -> Harness {
    let inbox = Arc::new(MemoryInboxStore::new());
    let campaigns = Arc::new(MemoryCampaignStore::new());
    let suppressions = Arc::new(MemorySuppressionStore::new());
    let audit = Arc::new(MemoryAuditLog::new());
    let publisher: Arc<dyn MessagePublisher> = Arc::new(MessagingService::from_parts(
        inbox.clone(),
        campaigns.clone(),
        Arc::new(StaticAudienceResolver {
            all_user_ids: vec!["u1".into()],
        }),
        Arc::new(EmptyRecipientDirectory),
        suppressions.clone(),
        Arc::new(RealtimeHub::new()),
        None,
        Arc::new(support::TestEmailTransport),
        Arc::new(support::TestSmsTransport),
    ));
    let template_service = Arc::new(TemplateService::seeded_memory());
    let state = MessagingHttpState {
        inbox: inbox.clone(),
        campaigns: campaigns.clone(),
        publisher,
        suppressions,
        audit: audit.clone() as SharedAudit,
        template_store: template_service.store().clone(),
        email: Arc::new(support::TestEmailTransport),
        optouts: Arc::new(MemoryOptoutStore::new()),
        test_send_limiter: Arc::new(TestSendLimiter::new()),
        test_send_allow: Arc::from(vec!["ops@example.com".to_string()]),
        tenant_scoped: false,
    };
    let router = messaging_protected_routes(state).router;
    Harness {
        inbox,
        campaigns,
        audit,
        template_store: template_service.store().clone(),
        router,
    }
}

fn request(method: &str, uri: &str, user: Option<&CurrentUser>, body: Value) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(http::header::CONTENT_TYPE, "application/json");
    if uri.contains("/send") {
        builder = builder.header("idempotency-key", "http-test-idem-0001");
    }
    let mut req = builder.body(Body::from(body.to_string())).unwrap();
    if let Some(user) = user {
        req.extensions_mut().insert(auth_session(user));
    }
    req
}

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

fn platform_user(perms: &[&str]) -> CurrentUser {
    let mut user = user_with(perms);
    user.tenant = forge_auth::TenantBinding::Global;
    user.user.is_super_admin = true;
    user
}

#[tokio::test]
async fn control_inbox_hides_tenant_rows() {
    let h = harness();
    h.inbox
        .create(InboxRecord::new(
            &Recipient::operator_deployment("u1"),
            "deploy",
            "body",
            1,
        ))
        .await
        .unwrap();
    h.inbox
        .create(InboxRecord::new(
            &Recipient::operator_in("default", "u1"),
            "tenant",
            "body",
            2,
        ))
        .await
        .unwrap();

    let control = platform_user(&["messaging.inbox.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/inbox",
            Some(&control),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["total"], json!(1));
    assert_eq!(body["data"][0]["title"], json!("deploy"));
    assert_eq!(body["data"][0]["data_scope"], json!("deployment"));

    let tenant = user_with(&["messaging.inbox.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/inbox",
            Some(&tenant),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["total"], json!(1));
    assert_eq!(body["data"][0]["title"], json!("tenant"));
    assert_eq!(body["data"][0]["data_scope"], json!("tenant"));
}

#[tokio::test]
async fn inbox_requires_auth_and_read_permission() {
    let h = harness();
    let anonymous = h
        .router
        .clone()
        .oneshot(request("GET", "/admin/messaging/inbox", None, Value::Null))
        .await
        .unwrap();
    assert_eq!(anonymous.status(), StatusCode::UNAUTHORIZED);

    let denied = user_with(&["orders.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/inbox",
            Some(&denied),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let allowed = user_with(&["messaging.inbox.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/inbox",
            Some(&allowed),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert!(body.get("categories").is_some());
}

#[tokio::test]
async fn inbox_delete_requires_manage_and_is_self_scoped() {
    let h = harness();
    let mine = InboxRecord::new(&Recipient::operator("u1"), "mine", "body", 10);
    let their = InboxRecord::new(&Recipient::operator("u2"), "theirs", "body", 11);
    let mine_id = mine.id.clone();
    let their_id = their.id.clone();
    h.inbox.create(mine).await.unwrap();
    h.inbox.create(their).await.unwrap();

    let read_only = user_with(&["messaging.inbox.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/inbox/delete",
            Some(&read_only),
            json!({ "ids": [mine_id, their_id] }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let manager = user_with(&["messaging.inbox.read", "messaging.inbox.manage"]);
    let empty = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/inbox/delete",
            Some(&manager),
            json!({ "ids": [] }),
        ))
        .await
        .unwrap();
    assert_eq!(empty.status(), StatusCode::BAD_REQUEST);

    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/inbox/delete",
            Some(&manager),
            json!({ "ids": [mine_id, their_id] }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["deleted"], json!(1));
    let (mine_rows, _, _) = h
        .inbox
        .page(
            &Recipient::operator("u1"),
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .unwrap();
    assert!(mine_rows.is_empty());
    let (their_rows, _, _) = h
        .inbox
        .page(
            &Recipient::operator("u2"),
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .unwrap();
    assert_eq!(their_rows.len(), 1);
}

#[tokio::test]
async fn inbox_clear_read_keeps_unread() {
    let h = harness();
    let unread = InboxRecord::new(&Recipient::operator("u1"), "unread", "body", 10);
    let read = InboxRecord::new(&Recipient::operator("u1"), "read", "body", 11);
    let read_id = read.id.clone();
    h.inbox.create(unread).await.unwrap();
    h.inbox.create(read).await.unwrap();
    h.inbox
        .mark_read(&Recipient::operator("u1"), &[read_id], 20)
        .await
        .unwrap();

    let manager = user_with(&["messaging.inbox.read", "messaging.inbox.manage"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/inbox/clear-read",
            Some(&manager),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(json_body(res).await["deleted"], json!(1));
    let (rows, total, _) = h
        .inbox
        .page(
            &Recipient::operator("u1"),
            forge_module_messaging::InboxFilter::page(0, 10),
        )
        .await
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(rows[0].title, "unread");
}

#[tokio::test]
async fn retry_route_caps_batch_and_respects_unknown_campaign() {
    let h = harness();
    let sender = user_with(&["messaging.campaign.send"]);
    let ids: Vec<String> = (0..=200).map(|i| format!("d{i}")).collect();
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/deliveries/retry",
            Some(&sender),
            json!({ "ids": ids }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/campaigns/missing/retry-failed",
            Some(&sender),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn retry_writes_an_audit_entry() {
    let h = harness();
    h.campaigns
        .save_delivery(DeliveryRecord {
            tenant_id: "default".into(),
            id: "d1".into(),
            campaign_id: Some("c1".into()),
            notification_id: None,
            user_id: "u1".into(),
            recipient_kind: "operator".into(),
            channel: "email".into(),
            address: Some("u1@example.com".into()),
            status: "failed".into(),
            error: Some("smtp down".into()),
            attempts: 2,
            updated_at_unix: 100,
            title: Some("Hi".into()),
            body: Some("Body".into()),
            payload_json: None,
            provider: None,
            provider_message_id: None,
            error_class: Some("transient".into()),
            next_attempt_at: None,
            lease_until: None,
        })
        .await
        .unwrap();
    let sender = user_with(&["messaging.campaign.send"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/deliveries/retry",
            Some(&sender),
            json!({ "ids": ["d1"] }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["data"]["retried"], json!(1));
    let entries = h.audit.list_recent(10).await;
    assert!(entries.iter().any(|entry| entry.action == "retry"));
    let row = h.campaigns.get_delivery("d1").await.unwrap().unwrap();
    assert_eq!(row.status, "pending");
    assert_eq!(row.attempts, 0);
}

#[tokio::test]
async fn foreign_draft_cannot_be_edited_or_sent_without_scope() {
    let h = harness();
    h.campaigns
        .save_campaign(CampaignRecord {
            tenant_id: "default".into(),
            id: "draft-1".into(),
            title: "Other operator draft".into(),
            body: "Body".into(),
            level: "info".into(),
            link: None,
            audience_kind: "all".into(),
            audience_json: json!({}),
            channels_json: json!(["in_app"]),
            status: "draft".into(),
            created_by: Some("u2".into()),
            created_at_unix: 1,
            sent_at_unix: None,
            recipient_kind: "operator".into(),
            category: "announce".into(),
            idempotency_key: None,
            locale: "zh".into(),
            fanout_cursor: None,
            snapshot_frozen: false,
            fanout_attempts: 0,
            fanout_updated_at: None,
            sms_template_key: None,
            sms_params_json: json!({}),
        })
        .await
        .unwrap();

    let editor = user_with(&["messaging.campaign.create"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/campaigns",
            Some(&editor),
            json!({ "title": "Edited", "body": "Body", "draft_id": "draft-1" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let scoped = user_with(&[
        "messaging.campaign.create",
        "messaging.campaign.audience_all",
    ]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/campaigns",
            Some(&scoped),
            json!({ "title": "Edited", "body": "Body", "draft_id": "draft-1" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let sender = user_with(&["messaging.campaign.send"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/campaigns/draft-1/cancel",
            Some(&sender),
            json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            "/admin/messaging/campaigns/send",
            Some(&sender),
            json!({ "title": "Edited", "body": "Body", "draft_id": "draft-1" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn preview_and_test_send_are_gated() {
    let h = harness();
    let templates = h.template_store.list("default").await.unwrap();
    let email = templates
        .into_iter()
        .find(|t| t.channel == forge_module_messaging_api::Channel::Email)
        .expect("seeded email template");
    let uri = format!("/admin/messaging/templates/{}/preview", email.id);
    let denied = user_with(&["messaging.campaign.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            &uri,
            Some(&denied),
            json!({ "variables": { "code": "1", "ttl_minutes": "5" } }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let reader = user_with(&["messaging.template.read"]);
    let mut vars = json!({ "variables": {} });
    for key in &email.variables {
        vars["variables"][key] = json!("x");
    }
    let res = h
        .router
        .clone()
        .oneshot(request("POST", &uri, Some(&reader), vars.clone()))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let send_uri = format!("/admin/messaging/templates/{}/test-send", email.id);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            &send_uri,
            Some(&reader),
            json!({
                "destination": "ops@example.com",
                "variables": vars["variables"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    let sender = user_with(&["messaging.template.test_send"]);
    let denied_dest = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            &send_uri,
            Some(&sender),
            json!({
                "destination": "stranger@example.com",
                "variables": vars["variables"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(denied_dest.status(), StatusCode::BAD_REQUEST);

    for _ in 0..5 {
        let res = h
            .router
            .clone()
            .oneshot(request(
                "POST",
                &send_uri,
                Some(&sender),
                json!({
                    "destination": "ops@example.com",
                    "variables": vars["variables"],
                }),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
    let res = h
        .router
        .clone()
        .oneshot(request(
            "POST",
            &send_uri,
            Some(&sender),
            json!({
                "destination": "ops@example.com",
                "variables": vars["variables"],
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[test]
fn templates_resource_is_audited_and_versioned() {
    let spec = forge_module_messaging::templates_resource_definition();
    assert_eq!(spec.id, "messaging.templates");
    assert_eq!(spec.admin_route_prefix(), "/admin/templates");
    assert_eq!(spec.version_field.as_deref(), Some("version"));
    assert!(spec.capabilities.audit);
}

fn sample_delivery(status: &str) -> DeliveryRecord {
    DeliveryRecord {
        tenant_id: "default".into(),
        id: format!("d-{status}"),
        campaign_id: Some("c-progress".into()),
        notification_id: None,
        user_id: "u1".into(),
        recipient_kind: "operator".into(),
        channel: "email".into(),
        address: Some("alice@example.com".into()),
        status: status.into(),
        error: Some("smtp failed for alice@example.com".into()),
        attempts: 1,
        updated_at_unix: 100,
        title: Some("Hi".into()),
        body: Some("Body".into()),
        payload_json: None,
        provider: None,
        provider_message_id: None,
        error_class: None,
        next_attempt_at: None,
        lease_until: None,
    }
}

#[tokio::test]
async fn campaign_progress_is_in_flight_while_deliveries_are_pending() {
    let h = harness();
    h.campaigns
        .save_campaign(CampaignRecord {
            tenant_id: "default".into(),
            id: "c-progress".into(),
            title: "Progress".into(),
            body: "Body".into(),
            level: "info".into(),
            link: None,
            audience_kind: "all".into(),
            audience_json: json!({}),
            channels_json: json!(["email"]),
            status: "sending".into(),
            created_by: Some("u1".into()),
            created_at_unix: 1,
            sent_at_unix: None,
            recipient_kind: "operator".into(),
            category: "announce".into(),
            idempotency_key: None,
            locale: "zh".into(),
            fanout_cursor: None,
            snapshot_frozen: false,
            fanout_attempts: 0,
            fanout_updated_at: None,
            sms_template_key: None,
            sms_params_json: json!({}),
        })
        .await
        .unwrap();
    h.campaigns
        .save_delivery(sample_delivery("pending"))
        .await
        .unwrap();
    h.campaigns
        .save_delivery({
            let mut row = sample_delivery("sent");
            row.id = "d-sent".into();
            row.address = Some("bob@example.com".into());
            row.error = None;
            row
        })
        .await
        .unwrap();

    let reader = user_with(&["messaging.campaign.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/campaigns/c-progress",
            Some(&reader),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    assert_eq!(body["truth"], json!("in_flight"));
    assert_eq!(body["progress"]["pending"], json!(1));
    assert_eq!(body["progress"]["sent"], json!(1));
    assert_eq!(body["progress"]["sending"], json!(0));
}

#[tokio::test]
async fn deliveries_address_and_error_are_masked_without_pii_permission() {
    let h = harness();
    h.campaigns
        .save_delivery(sample_delivery("failed"))
        .await
        .unwrap();
    let reader = user_with(&["messaging.delivery.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/deliveries",
            Some(&reader),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let row = &body["data"][0];
    assert_eq!(row["address"], json!("a***@example.com"));
    assert_ne!(row["error"], json!("smtp failed for alice@example.com"));
    assert!(!row["error"]
        .as_str()
        .unwrap_or("")
        .contains("alice@example.com"));
}

#[tokio::test]
async fn deliveries_address_is_plaintext_with_pii_permission() {
    let h = harness();
    h.campaigns
        .save_delivery(sample_delivery("failed"))
        .await
        .unwrap();
    let reader = user_with(&["messaging.delivery.read", "messaging.delivery.pii"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/deliveries?include_address=1",
            Some(&reader),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = json_body(res).await;
    let row = &body["data"][0];
    assert_eq!(row["address"], json!("alice@example.com"));
    assert_eq!(row["error"], json!("smtp failed for alice@example.com"));
}

#[tokio::test]
async fn export_header_lists_redacted_columns() {
    let h = harness();
    h.campaigns
        .save_delivery(sample_delivery("failed"))
        .await
        .unwrap();
    let reader = user_with(&["messaging.delivery.read"]);
    let res = h
        .router
        .clone()
        .oneshot(request(
            "GET",
            "/admin/messaging/deliveries/export",
            Some(&reader),
            Value::Null,
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    let csv = String::from_utf8(bytes.to_vec()).unwrap();
    let header = csv.lines().next().unwrap();
    assert!(header.contains("address_redacted"));
    assert!(header.contains("error_redacted"));
    assert!(!header.split(',').any(|c| c == "address"));
    assert!(!csv.contains("alice@example.com"));
}

use forge_module_messaging::*;
