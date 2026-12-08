use axum::body::Body;
use axum::routing::get;
use axum::{Json, Router};
use forge_auth::{
    auth_session_optional, auth_session_required, memory_auth, CurrentUser, UserAccount, UserStatus,
};
use http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

async fn me(user: CurrentUser) -> Json<serde_json::Value> {
    Json(json!({ "id": user.user.id, "username": user.user.username }))
}

async fn public() -> Json<serde_json::Value> {
    Json(json!({ "ok": true }))
}

#[tokio::test]
async fn required_rejects_missing_session() {
    let (_users, _sessions, _svc, auth) = memory_auth();
    let app = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth));

    let response = app
        .oneshot(Request::builder().uri("/me").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn optional_allows_anonymous() {
    let (_users, _sessions, _svc, auth) = memory_auth();
    let app = Router::new()
        .route("/public", get(public))
        .layer(auth_session_optional(auth));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/public")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn required_accepts_valid_bearer() {
    let (users, _sessions, svc, auth) = memory_auth();
    let password = svc.hash_password("pw").unwrap();
    users
        .upsert(UserAccount {
            id: "u1".into(),
            username: "alice".into(),
            password,
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            attrs: Default::default(),
            allowed_entries: vec![],
            locale: String::new(),
            deleted: false,
        })
        .await
        .unwrap();
    let session = svc.login("alice", "pw").await.unwrap();

    let app = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/me")
                .header(
                    http::header::AUTHORIZATION,
                    format!("Bearer {}", session.session_id),
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}
