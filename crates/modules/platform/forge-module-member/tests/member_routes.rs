//! Principal-based member auth routes (C-end plan Task 4).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use forge_auth::{member_session_required, MemberAuthState};
use forge_module_member::verification::{
    MemoryVerificationChallengeStore, MemoryVerificationRateLimitStore, VerificationSecret,
};
use forge_module_member::verification_service::{VerificationService, VerificationServiceSlot};
use forge_module_member::{
    member_authenticated_routes, member_public_routes, DefaultClientAddressResolver,
    MemberAuthHttpState, MemberModule, MemberPublicState, MemberTenantPolicy, MemoryMemberStore,
    SharedMembers, WeChatLogin,
};
use forge_module_messaging_api::{
    VerificationChannel, VerificationDelivery, VerificationDeliveryMode,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use http::header::AUTHORIZATION;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

struct NoopDelivery;

struct DevWeChatLogin;

#[async_trait::async_trait]
impl WeChatLogin for DevWeChatLogin {
    async fn mnp_login(
        &self,
        _application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String> {
        Ok((format!("dev_mnp_{code}"), None))
    }

    async fn oa_login(
        &self,
        _application_id: &str,
        code: &str,
    ) -> Result<(String, Option<String>), String> {
        Ok((format!("dev_oa_{code}"), None))
    }
}

impl VerificationDelivery for NoopDelivery {
    fn channel(&self) -> VerificationChannel {
        VerificationChannel::Sms
    }

    fn send<'a>(
        &'a self,
        _request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        Box::pin(async {
            Ok(VerificationDeliveryReceipt {
                mode: VerificationDeliveryMode::Live,
                provider_request_id: None,
            })
        })
    }
}

fn verification(members: SharedMembers) -> VerificationServiceSlot {
    VerificationServiceSlot(Arc::new(VerificationService::new(
        VerificationSecret::new(b"member-routes-test-pepper"),
        Arc::new(MemoryVerificationChallengeStore::new()),
        Arc::new(MemoryVerificationRateLimitStore::new()),
        Arc::new(NoopDelivery),
        Arc::new(NoopDelivery),
        members,
    )))
}

fn public_app(members: SharedMembers) -> axum::Router {
    let verification = verification(members.clone());
    let state = MemberPublicState {
        members,
        wechat: Arc::new(DevWeChatLogin),
        verification,
        client_address: Arc::new(DefaultClientAddressResolver::new(false)),
        tenant_policy: MemberTenantPolicy::fixed("default"),
        tenant_gate: None,
    };
    member_public_routes(state).router
}

fn authed_app(members: SharedMembers) -> axum::Router {
    let resolver = MemberModule::resolver(members.clone());
    let state = MemberAuthHttpState {
        members: members.clone(),
        verification: verification(members.clone()),
        client_address: Arc::new(DefaultClientAddressResolver::new(false)),
    };
    member_authenticated_routes(state)
        .router
        .layer(member_session_required(MemberAuthState {
            resolver,
            tenant_products: None,
        }))
}

#[tokio::test]
async fn me_uses_principal_extractor_and_returns_member() {
    let store: SharedMembers = Arc::new(MemoryMemberStore::new());
    let member = store
        .create_with_identity(None, "Alice", "default")
        .await
        .unwrap();
    let token = store
        .issue_session(&member.id, Duration::from_secs(3600))
        .await
        .unwrap();

    let response = authed_app(store)
        .oneshot(
            Request::builder()
                .uri("/member/auth/me")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["member"]["id"], member.id);
    assert_eq!(body["member"]["nickname"], "Alice");
}

#[tokio::test]
async fn disabled_member_cannot_logout() {
    let store: SharedMembers = Arc::new(MemoryMemberStore::new());
    let member = store
        .create_with_identity(None, "Bob", "default")
        .await
        .unwrap();
    let token = store
        .issue_session(&member.id, Duration::from_secs(3600))
        .await
        .unwrap();
    store.set_status(&member.id, "disabled").await.unwrap();

    let response = authed_app(store.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/member/auth/logout")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(store.resolve_session(&token).await.unwrap().is_some());
}

#[tokio::test]
async fn verification_login_still_reachable_without_token() {
    let store: SharedMembers = Arc::new(MemoryMemberStore::new());
    let response = public_app(store)
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/member/auth/verification/login")
                .header("content-type", "application/json")
                .body(Body::from(json!({}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(
        response.status().is_client_error(),
        "expected validation failure, got {}",
        response.status()
    );
}

#[tokio::test]
async fn verification_send_requires_tenant_header_when_configured() {
    let store: SharedMembers = Arc::new(MemoryMemberStore::new());
    let verification = verification(store.clone());
    let state = MemberPublicState {
        members: store,
        wechat: Arc::new(DevWeChatLogin),
        verification,
        client_address: Arc::new(DefaultClientAddressResolver::new(false)),
        tenant_policy: MemberTenantPolicy {
            default_tenant: "default".into(),
            header_name: Some("x-forge-tenant".into()),
            header_required: true,
            allowlist: Vec::new(),
        },
        tenant_gate: None,
    };
    let router = member_public_routes(state).router;
    let missing = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/member/auth/verification/send")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"channel":"sms","destination":"+8613900000000"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::BAD_REQUEST);

    let okish = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/member/auth/verification/send")
                .header("content-type", "application/json")
                .header("x-forge-tenant", "tenant-b")
                .body(Body::from(
                    json!({"channel":"sms","destination":"+8613900000000"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    // Past tenant gate (delivery/rate may still fail closed for noop).
    assert_ne!(okish.status(), StatusCode::BAD_REQUEST);
}
