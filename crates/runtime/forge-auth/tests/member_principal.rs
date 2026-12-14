//! Member-authenticated route class (ADR-029 / C-end plan Task 3).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use forge_auth::{
    member_session_required, AuthError, MemberAuthState, MemberPrincipal, MemberSessionResolver,
    SESSION_COOKIE_NAME,
};
use http::header::{AUTHORIZATION, COOKIE};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tower::ServiceExt;

struct FixedResolver {
    principal: MemberPrincipal,
}

impl MemberSessionResolver for FixedResolver {
    fn resolve<'a>(
        &'a self,
        token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Option<MemberPrincipal>, AuthError>> + Send + 'a>> {
        let ok = token == "good-token";
        let principal = self.principal.clone();
        Box::pin(async move {
            if ok {
                Ok(Some(principal))
            } else {
                Ok(None)
            }
        })
    }
}

async fn me(principal: MemberPrincipal) -> Json<Value> {
    Json(serde_json::json!({
        "member_id": principal.member_id,
        "test_only": principal.test_only,
    }))
}

fn app(resolver: Arc<dyn MemberSessionResolver>) -> Router {
    let state = MemberAuthState { resolver };
    Router::new()
        .route("/member/auth/me", get(me))
        .layer(member_session_required(state))
}

#[tokio::test]
async fn missing_bearer_returns_401_empty_body() {
    let router = app(Arc::new(FixedResolver {
        principal: MemberPrincipal {
            member_id: "m1".into(),
            tenant_id: "default".into(),
            test_only: false,
        },
    }));
    let response = router
        .oneshot(
            Request::builder()
                .uri("/member/auth/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(bytes.is_empty(), "expected empty body, got {bytes:?}");
}

#[tokio::test]
async fn forge_session_cookie_is_not_accepted_on_member_routes() {
    let router = app(Arc::new(FixedResolver {
        principal: MemberPrincipal {
            member_id: "m1".into(),
            tenant_id: "default".into(),
            test_only: false,
        },
    }));
    let response = router
        .oneshot(
            Request::builder()
                .uri("/member/auth/me")
                .header(COOKIE, format!("{SESSION_COOKIE_NAME}=good-token"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn valid_token_injects_principal_with_test_only() {
    let router = app(Arc::new(FixedResolver {
        principal: MemberPrincipal {
            member_id: "m42".into(),
            tenant_id: "acme".into(),
            test_only: true,
        },
    }));
    let response = router
        .oneshot(
            Request::builder()
                .uri("/member/auth/me")
                .header(AUTHORIZATION, "Bearer good-token")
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
    assert_eq!(body["member_id"], "m42");
    assert_eq!(body["test_only"], true);
}
