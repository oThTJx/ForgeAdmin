use forge_module_messaging_api::RecipientKind;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use forge_module_messaging::{
    messaging_public_routes, MemoryOptoutStore, MessagingPublicState, OptoutStore,
    UnsubscribeSigner,
};
use forge_module_messaging_api::Channel;
use std::sync::Arc;
use tower::ServiceExt;

struct App {
    router: axum::Router,
    signer: Arc<UnsubscribeSigner>,
    optouts: Arc<MemoryOptoutStore>,
}

impl App {
    fn new() -> Self {
        let signer = Arc::new(UnsubscribeSigner::new(
            [7u8; 32],
            "https://app.test".into(),
        ));
        let optouts = Arc::new(MemoryOptoutStore::new());
        let router = messaging_public_routes(MessagingPublicState {
            signer: Some(signer.clone()),
            optouts: optouts.clone(),
        })
        .router;
        Self {
            router,
            signer,
            optouts,
        }
    }

    fn token(&self, user_id: &str, channel: &str) -> String {
        let ch = match channel {
            "sms" => Channel::Sms,
            _ => Channel::Email,
        };
        self.signer.sign(user_id, ch)
    }

    async fn get(&self, path: &str) -> axum::http::Response<Body> {
        self.router
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn post(&self, path: &str) -> axum::http::Response<Body> {
        self.router
            .clone()
            .oneshot(Request::post(path).body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn opted_out(&self, user_id: &str) -> bool {
        self.optouts
            .is_opted_out(RecipientKind::Operator, user_id, Channel::Email)
            .await
            .unwrap()
    }
}

async fn body_text(response: axum::http::Response<Body>) -> String {
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn get_never_writes_post_is_idempotent() {
    let app = App::new();
    let t = app.token("u1", "email");
    let g = app.get(&format!("/messaging/unsubscribe?token={t}")).await;
    assert_eq!(g.status(), StatusCode::OK);
    assert!(body_text(g).await.contains("<form"));
    assert!(!app.opted_out("u1").await);
    assert_eq!(
        app.post(&format!("/messaging/unsubscribe?token={t}"))
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.post(&format!("/messaging/unsubscribe?token={t}"))
            .await
            .status(),
        StatusCode::OK
    );
    assert!(app.opted_out("u1").await);
}

#[tokio::test]
async fn forged_mac_is_rejected() {
    let app = App::new();
    let mut t = app.token("u1", "email");
    t.pop();
    let g = app.get(&format!("/messaging/unsubscribe?token={t}")).await;
    assert_eq!(g.status(), StatusCode::BAD_REQUEST);
    assert!(!app.opted_out("u1").await);
    let p = app.post(&format!("/messaging/unsubscribe?token={t}")).await;
    assert_eq!(p.status(), StatusCode::BAD_REQUEST);
    assert!(!app.opted_out("u1").await);
}

#[tokio::test]
async fn missing_signer_is_unavailable() {
    let optouts = Arc::new(MemoryOptoutStore::new());
    let router = messaging_public_routes(MessagingPublicState {
        signer: None,
        optouts,
    })
    .router;
    let response = router
        .oneshot(
            Request::get("/messaging/unsubscribe?token=x")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}
