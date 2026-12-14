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
    Json(json!({
        "id": user.user.id,
        "username": user.user.username,
        "tenant_context": user
            .identity
            .attrs
            .get(forge_kernel::core::TENANT_CONTEXT_ATTR),
    }))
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

async fn login_user(
    users: &forge_auth::MemoryUserDirectory,
    svc: &forge_auth::DefaultAuthService,
    permissions: Vec<String>,
) -> String {
    let password = svc.hash_password("pw").unwrap();
    users
        .upsert(UserAccount {
            id: "u-tenant".into(),
            username: "tenant-admin".into(),
            password,
            status: UserStatus::Active,
            permissions,
            perm_version: 1,
            attrs: Default::default(),
            allowed_entries: vec![],
            locale: String::new(),
            deleted: false,
        })
        .await
        .unwrap();
    svc.login("tenant-admin", "pw").await.unwrap().session_id
}

#[tokio::test]
async fn platform_admin_tenant_header_sets_context() {
    let (users, _sessions, svc, auth) = memory_auth();
    let token = login_user(&users, &svc, vec!["*".into()]).await;
    let svc_router = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth.clone()));

    let response = svc_router
        .oneshot(
            Request::builder()
                .uri("/me")
                .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
                .header("x-forge-admin-tenant", "tenant-b")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["tenant_context"], "tenant-b");

    let response = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth))
        .oneshot(
            Request::builder()
                .uri("/me")
                .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
                .header("x-forge-admin-tenant", "Bad/Tenant")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn non_platform_actor_ignores_tenant_header() {
    let (users, _sessions, svc, auth) = memory_auth();
    let token = login_user(&users, &svc, vec!["system.user.access".into()]).await;
    let response = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth))
        .oneshot(
            Request::builder()
                .uri("/me")
                .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
                .header("x-forge-admin-tenant", "tenant-b")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(body["tenant_context"].is_null());
}
