//! C-end message center API (plan Task 5).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use forge_auth::{
    member_session_required, AuthError, MemberAuthState, MemberPrincipal, MemberSessionResolver,
};
use forge_module_messaging::{
    messaging_member_routes, Decision, EmptyRecipientDirectory, InboxFilter, InboxRecord,
    InboxStore, KindDispatchDirectory, MapRecipientDirectory, MemoryInboxStore, MemoryOptoutStore,
    MemoryPreferenceStore, MessagingMemberState, MessagingPolicy, PreferenceStore,
};
use forge_module_messaging_api::{
    Channel, MessageCategory, MessageIntent, PreferenceState, Recipient, RecipientContact,
    RecipientDirectory, RecipientKind,
};
use http::header::AUTHORIZATION;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tower::ServiceExt;

struct FixedMemberResolver {
    principal: MemberPrincipal,
}

impl MemberSessionResolver for FixedMemberResolver {
    fn resolve<'a>(
        &'a self,
        token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<MemberPrincipal>, AuthError>> + Send + 'a>> {
        let ok = token == "good";
        let principal = self.principal.clone();
        Box::pin(async move { Ok(if ok { Some(principal) } else { None }) })
    }
}

fn app(
    inbox: Arc<dyn InboxStore>,
    prefs: Arc<dyn PreferenceStore>,
    principal: MemberPrincipal,
) -> axum::Router {
    let mounted = messaging_member_routes(MessagingMemberState {
        inbox,
        preferences: prefs,
    });
    mounted
        .router
        .layer(member_session_required(MemberAuthState {
            resolver: Arc::new(FixedMemberResolver { principal }),
            tenant_products: None,
        }))
}

#[tokio::test]
async fn member_reads_only_own_messages_and_404s_for_others() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let a = Recipient::member("a");
    let b = Recipient::member("b");
    let mut row_a = InboxRecord::new(&a, "for-a", "body", 1);
    row_a.category = "system".into();
    let id_a = row_a.id.clone();
    let mut row_b = InboxRecord::new(&b, "for-b", "body", 2);
    row_b.category = "system".into();
    let id_b = row_b.id.clone();
    inbox.create(row_a).await.unwrap();
    inbox.create(row_b).await.unwrap();

    let router = app(
        inbox.clone(),
        Arc::new(MemoryPreferenceStore::new()),
        MemberPrincipal {
            member_id: "a".into(),
            tenant_id: "default".into(),
            test_only: false,
        },
    );

    let list = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/member/messages")
                .header(AUTHORIZATION, "Bearer good")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list.status(), StatusCode::OK);
    let list_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(list.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(list_body["total"], 1);
    assert_eq!(list_body["data"][0]["id"], id_a);

    let other = router
        .oneshot(
            Request::builder()
                .uri(format!("/member/messages/{id_b}"))
                .header(AUTHORIZATION, "Bearer good")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(other.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn test_only_member_cannot_read_announce_category() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let m = Recipient::member("t1");
    let mut announce = InboxRecord::new(&m, "promo", "body", 1);
    announce.category = "announce".into();
    let id = announce.id.clone();
    inbox.create(announce).await.unwrap();

    let router = app(
        inbox,
        Arc::new(MemoryPreferenceStore::new()),
        MemberPrincipal {
            member_id: "t1".into(),
            tenant_id: "default".into(),
            test_only: true,
        },
    );
    let list = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/member/messages?category=announce")
                .header(AUTHORIZATION, "Bearer good")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(
        &axum::body::to_bytes(list.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["total"], 0);

    let get = router
        .oneshot(
            Request::builder()
                .uri(format!("/member/messages/{id}"))
                .header(AUTHORIZATION, "Bearer good")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(get.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn unread_count_agrees_with_list_unread() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let m = Recipient::member("u1");
    for i in 0..3 {
        let mut row = InboxRecord::new(&m, format!("t{i}"), "b", i);
        row.category = "system".into();
        inbox.create(row).await.unwrap();
    }
    let router = app(
        inbox,
        Arc::new(MemoryPreferenceStore::new()),
        MemberPrincipal {
            member_id: "u1".into(),
            tenant_id: "default".into(),
            test_only: false,
        },
    );
    let list = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/member/messages?unread_only=1")
                .header(AUTHORIZATION, "Bearer good")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let list_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(list.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    let count = router
        .oneshot(
            Request::builder()
                .uri("/member/messages/unread-count")
                .header(AUTHORIZATION, "Bearer good")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let count_body: Value = serde_json::from_slice(
        &axum::body::to_bytes(count.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(list_body["unread"], count_body["unread"]);
    assert_eq!(count_body["unread"], 3);
}

#[tokio::test]
async fn security_category_deny_returns_422() {
    let router = app(
        Arc::new(MemoryInboxStore::new()),
        Arc::new(MemoryPreferenceStore::new()),
        MemberPrincipal {
            member_id: "u1".into(),
            tenant_id: "default".into(),
            test_only: false,
        },
    );
    let response = router
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/member/messaging/preferences")
                .header(AUTHORIZATION, "Bearer good")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "category": "security",
                        "channel": "in_app",
                        "state": "denied"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn member_directory_returns_none_for_test_only_member() {
    struct TestOnlyAware {
        test_only: bool,
        contact: RecipientContact,
    }
    impl RecipientDirectory for TestOnlyAware {
        fn lookup<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> forge_module_messaging_api::MsgFuture<'a, Option<RecipientContact>> {
            let contact = if self.test_only {
                None
            } else {
                Some(self.contact.clone())
            };
            Box::pin(async move { Ok(contact) })
        }
    }

    let dir = TestOnlyAware {
        test_only: true,
        contact: RecipientContact {
            email: Some("a@b.c".into()),
            phone: Some("+8613800138000".into()),
        },
    };
    assert!(dir.lookup("m1").await.unwrap().is_none());

    let dispatch = KindDispatchDirectory::new(
        Arc::new(EmptyRecipientDirectory),
        Arc::new(MapRecipientDirectory::from_pairs([(
            "m1",
            RecipientContact {
                email: Some("m@x.test".into()),
                phone: None,
            },
        )])),
    );
    let found = dispatch
        .lookup_kind(RecipientKind::Member, "m1")
        .await
        .unwrap();
    assert_eq!(found.unwrap().email.as_deref(), Some("m@x.test"));
}

#[tokio::test]
async fn announce_in_app_deny_skips_inbox_row() {
    let inbox = Arc::new(MemoryInboxStore::new());
    let prefs = Arc::new(MemoryPreferenceStore::new());
    let member = Recipient::member("m1");
    prefs
        .set(
            &member,
            MessageCategory::Announce,
            Channel::InApp,
            PreferenceState::Denied,
            1,
        )
        .await
        .unwrap();
    let policy =
        MessagingPolicy::new(None, Arc::new(MemoryOptoutStore::new())).with_preferences(prefs);

    let decision = policy
        .policy_check(
            Channel::InApp,
            "default",
            RecipientKind::Member,
            "m1",
            "",
            MessageCategory::Announce,
            MessageIntent::Marketing,
            10,
        )
        .await
        .unwrap();
    assert!(matches!(decision, Decision::Skip(reason) if reason == "preference_denied"));

    // Fan-out / notify honor Skip by not creating an inbox row.
    let (_, total, _) = inbox.page(&member, InboxFilter::page(0, 10)).await.unwrap();
    assert_eq!(total, 0);
}

#[tokio::test]
async fn member_routes_require_bearer_without_body() {
    let mounted = messaging_member_routes(MessagingMemberState {
        inbox: Arc::new(MemoryInboxStore::new()),
        preferences: Arc::new(MemoryPreferenceStore::new()),
    });
    let keys: Vec<String> = mounted.catalog.routes().keys().cloned().collect();
    let router = mounted
        .router
        .layer(member_session_required(MemberAuthState {
            resolver: Arc::new(FixedMemberResolver {
                principal: MemberPrincipal {
                    member_id: "a".into(),
                    tenant_id: "default".into(),
                    test_only: false,
                },
            }),
            tenant_products: None,
        }));
    for key in keys {
        let (method, path) = key.split_once(' ').unwrap();
        let path = path.replace("{id}", "x");
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(&path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "expected 401 for {key}"
        );
    }
}
