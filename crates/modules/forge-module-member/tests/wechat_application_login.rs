use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use forge_module_member::{
    member_public_routes, MemberPublicState, MemoryMemberStore, SmsCodeStore, SmsSendLimiter,
    WeChatLogin,
};
use forge_module_messaging_api::{MsgFuture, SmsMessage, SmsTransport};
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

struct NoopSms;

impl SmsTransport for NoopSms {
    fn send<'a>(&'a self, _to: &'a str, _body: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn send_message<'a>(&'a self, _msg: &'a SmsMessage) -> MsgFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test]
async fn mnp_login_uses_requested_application_id() {
    let wechat = Arc::new(RecordingWeChat {
        application_id: Mutex::new(None),
    });
    let state = MemberPublicState {
        members: Arc::new(MemoryMemberStore::new()),
        sms: Arc::new(NoopSms),
        codes: Arc::new(SmsCodeStore::new()),
        limiter: Arc::new(SmsSendLimiter::new(20, 40, 10, 40, 600)),
        wechat: wechat.clone(),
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
