use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use forge_module_member::verification::{
    MemoryVerificationChallengeStore, MemoryVerificationRateLimitStore, VerificationSecret,
};
use forge_module_member::verification_service::{VerificationService, VerificationServiceSlot};
use forge_module_member::{
    member_public_routes, DefaultClientAddressResolver, MemberPublicState, MemberTenantPolicy,
    MemoryMemberStore, WeChatLogin,
};
use forge_module_messaging_api::{
    VerificationChannel, VerificationDelivery, VerificationDeliveryMode,
    VerificationDeliveryReceipt, VerificationFuture, VerificationRequest,
};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

struct RecordingWeChat {
    application_id: Mutex<Option<String>>,
}

#[async_trait::async_trait]
impl WeChatLogin for RecordingWeChat {
    async fn mnp_login(
        &self,
        application_id: &str,
        _code: &str,
    ) -> Result<(String, Option<String>), String> {
        *self.application_id.lock().unwrap() = Some(application_id.to_string());
        Ok(("openid-1".into(), None))
    }

    async fn oa_login(
        &self,
        _application_id: &str,
        _code: &str,
    ) -> Result<(String, Option<String>), String> {
        Ok(("openid-oa".into(), None))
    }
}

struct NoopVerification;

impl VerificationDelivery for NoopVerification {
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

#[tokio::test]
async fn mnp_login_uses_requested_application_id() {
    let wechat = Arc::new(RecordingWeChat {
        application_id: Mutex::new(None),
    });
    let members = Arc::new(MemoryMemberStore::new());
    let verification = Arc::new(VerificationService::new(
        VerificationSecret::new(b"wechat-test-pepper"),
        Arc::new(MemoryVerificationChallengeStore::new()),
        Arc::new(MemoryVerificationRateLimitStore::new()),
        Arc::new(NoopVerification),
        Arc::new(NoopVerification),
        members.clone(),
    ));
    let state = MemberPublicState {
        members,
        wechat: wechat.clone(),
        verification: VerificationServiceSlot(verification),
        client_address: Arc::new(DefaultClientAddressResolver::new(false)),
        tenant_policy: MemberTenantPolicy::fixed("default"),
        tenant_gate: None,
    };
    let router = member_public_routes(state).router;
    let response = router
        .oneshot(
            Request::post("/member/auth/wechat/mnp/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"application_id":"app_mnp","code":"wx-code"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        wechat.application_id.lock().unwrap().as_deref(),
        Some("app_mnp")
    );
}
