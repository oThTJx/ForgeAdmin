use async_trait::async_trait;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use forge_admin_server::wiring::verification_delivery::PolicyVerificationDelivery;
use forge_module_integrations::verification_policy::{
    MemoryVerificationPolicyStore, MemoryVerificationTestInbox, VerificationPolicy,
    VerificationPolicyStore, VerificationTestInbox,
};
use forge_module_member::verification::{
    MemoryVerificationChallengeStore, MemoryVerificationRateLimitStore, VerificationCodeGenerator,
    VerificationSecret,
};
use forge_module_member::{
    member_public_routes, ClientAddressResolver, DefaultClientAddressResolver, MemberIdentity,
    MemberPublicState, MemberStore, MemoryMemberStore, VerificationService,
    VerificationServiceSlot, WeChatLogin,
};
use forge_module_messaging_api::{
    VerificationChannel, VerificationDelivery, VerificationDeliveryMode,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use tower::ServiceExt;

struct FixedCode;

impl VerificationCodeGenerator for FixedCode {
    fn generate(&self) -> Result<String, forge_module_member::verification::VerificationError> {
        Ok("123456".into())
    }
}

struct LiveOk;

#[async_trait]
impl VerificationDelivery for LiveOk {
    fn channel(&self) -> VerificationChannel {
        VerificationChannel::Email
    }

    fn send<'a>(
        &'a self,
        _request: &'a VerificationRequest,
    ) -> VerificationFuture<'a, VerificationDeliveryReceipt> {
        Box::pin(async {
            Ok(VerificationDeliveryReceipt {
                mode: VerificationDeliveryMode::Live,
                provider_request_id: Some("live-1".into()),
            })
        })
    }
}

struct NoopWeChat;

#[async_trait]
impl WeChatLogin for NoopWeChat {
    async fn mnp_login(
        &self,
        _application_id: &str,
        _code: &str,
    ) -> Result<(String, Option<String>), String> {
        Ok(("openid".into(), None))
    }

    async fn oa_login(
        &self,
        _application_id: &str,
        _code: &str,
    ) -> Result<(String, Option<String>), String> {
        Ok(("openid".into(), None))
    }
}

async fn test_state(
    test_mode: bool,
    destination: &str,
) -> (
    axum::Router,
    Arc<MemoryMemberStore>,
    Arc<MemoryVerificationTestInbox>,
) {
    let members = Arc::new(MemoryMemberStore::new());
    if test_mode {
        let member = members
            .create_with_identity(
                Some(
                    MemberIdentity::mobile(destination)
                        .unwrap_or_else(|_| MemberIdentity::email(destination).unwrap()),
                ),
                "tester",
                "default",
            )
            .await
            .unwrap();
        members.set_test_only(&member.id, true).await.unwrap();
    }
    let policies = Arc::new(MemoryVerificationPolicyStore::new());
    policies
        .put(
            VerificationPolicy::try_new(
                VerificationChannel::Sms,
                test_mode,
                if test_mode {
                    vec![destination.into()]
                } else {
                    vec![]
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let inbox = Arc::new(MemoryVerificationTestInbox::with_pepper(b"test-inbox"));
    let live = Arc::new(
        forge_admin_server::wiring::verification_delivery::DisabledVerificationDelivery::new(
            VerificationChannel::Sms,
            "live sms disabled",
        ),
    );
    let sms_delivery: Arc<dyn VerificationDelivery> = Arc::new(PolicyVerificationDelivery::new(
        VerificationChannel::Sms,
        live,
        policies.clone() as Arc<dyn VerificationPolicyStore>,
        inbox.clone() as Arc<dyn VerificationTestInbox>,
    ));
    let email_delivery: Arc<dyn VerificationDelivery> = Arc::new(PolicyVerificationDelivery::new(
        VerificationChannel::Email,
        Arc::new(LiveOk),
        policies,
        inbox.clone(),
    ));
    let verification = Arc::new(
        VerificationService::new(
            VerificationSecret::new(b"service-pepper"),
            Arc::new(MemoryVerificationChallengeStore::new()),
            Arc::new(MemoryVerificationRateLimitStore::new()),
            email_delivery,
            sms_delivery,
            members.clone(),
        )
        .with_generator(Arc::new(FixedCode)),
    );
    let router = member_public_routes(MemberPublicState {
        members: members.clone(),
        wechat: Arc::new(NoopWeChat),
        verification: VerificationServiceSlot(verification),
        client_address: Arc::new(DefaultClientAddressResolver::new(false)),
        tenant_policy: forge_module_member::MemberTenantPolicy::fixed("default"),
        tenant_gate: None,
    })
    .router;
    (router, members, inbox)
}

async fn post(
    router: axum::Router,
    path: &str,
    body: serde_json::Value,
) -> (StatusCode, serde_json::Value) {
    let response = router
        .oneshot(
            Request::post(path)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn test_delivery_never_returns_code_and_test_member_can_login() {
    let (router, _members, inbox) = test_state(true, "+8613900000000").await;
    let (status, body) = post(
        router.clone(),
        "/member/auth/verification/send",
        json!({"channel":"sms","destination":"+8613900000000"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["delivery"], "test");
    assert!(!body.to_string().contains("123456"));
    let message = inbox.list(0).await.unwrap().remove(0);
    assert_eq!(
        inbox.reveal(&message.id, 0, "admin").await.unwrap(),
        "123456"
    );
    let (status, body) = post(
        router,
        "/member/auth/verification/login",
        json!({"channel":"sms","destination":"+8613900000000","code":"123456"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["token"].as_str().unwrap().starts_with("mbr_"));
}

#[tokio::test]
async fn live_delivery_uses_provider() {
    let (router, _members, _inbox) = test_state(false, "+8613900000000").await;
    let (status, body) = post(
        router.clone(),
        "/member/auth/verification/send",
        json!({"channel":"email","destination":"member@example.com"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["delivery"], "live");
    let (status, body) = post(
        router,
        "/member/auth/verification/login",
        json!({"channel":"email","destination":"member@example.com","code":"123456"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["member"]["email"], "member@example.com");
}

#[tokio::test]
async fn test_delivery_rejects_normal_member() {
    let members = Arc::new(MemoryMemberStore::new());
    members
        .create_with_identity(
            Some(MemberIdentity::mobile("13900000000").unwrap()),
            "normal",
            "default",
        )
        .await
        .unwrap();
    let policies = Arc::new(MemoryVerificationPolicyStore::new());
    policies
        .put(VerificationPolicy::try_new(VerificationChannel::Sms, true, vec![]).unwrap())
        .await
        .unwrap();
    let inbox = Arc::new(MemoryVerificationTestInbox::with_pepper(b"test-inbox"));
    let live: Arc<dyn VerificationDelivery> = Arc::new(
        forge_admin_server::wiring::verification_delivery::DisabledVerificationDelivery::new(
            VerificationChannel::Sms,
            "live sms disabled",
        ),
    );
    let sms: Arc<dyn VerificationDelivery> = Arc::new(PolicyVerificationDelivery::new(
        VerificationChannel::Sms,
        live,
        policies.clone() as Arc<dyn VerificationPolicyStore>,
        inbox.clone(),
    ));
    let email: Arc<dyn VerificationDelivery> = Arc::new(PolicyVerificationDelivery::new(
        VerificationChannel::Email,
        Arc::new(LiveOk),
        policies,
        inbox,
    ));
    let service = Arc::new(
        VerificationService::new(
            VerificationSecret::new(b"service-pepper"),
            Arc::new(MemoryVerificationChallengeStore::new()),
            Arc::new(MemoryVerificationRateLimitStore::new()),
            email,
            sms,
            members.clone(),
        )
        .with_generator(Arc::new(FixedCode)),
    );
    let router = member_public_routes(MemberPublicState {
        members,
        wechat: Arc::new(NoopWeChat),
        verification: VerificationServiceSlot(service),
        client_address: Arc::new(DefaultClientAddressResolver::new(false)),
        tenant_policy: forge_module_member::MemberTenantPolicy::fixed("default"),
        tenant_gate: None,
    })
    .router;
    let (status, _) = post(
        router,
        "/member/auth/verification/send",
        json!({"channel":"sms","destination":"+8613900000000"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[test]
fn forwarded_ip_is_ignored_without_trusted_proxy() {
    let headers = header_map("203.0.113.9");
    let peer: SocketAddr = "127.0.0.1:9000".parse().unwrap();
    assert_eq!(
        DefaultClientAddressResolver::new(false).resolve(&headers, Some(peer)),
        "127.0.0.1"
    );
    assert_eq!(
        DefaultClientAddressResolver::new(true).resolve(&headers, Some(peer)),
        "203.0.113.9"
    );
}

fn header_map(forwarded: &str) -> axum::http::HeaderMap {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(
        "x-forwarded-for",
        axum::http::HeaderValue::from_str(forwarded).unwrap(),
    );
    headers
}

use forge_module_member::*;
