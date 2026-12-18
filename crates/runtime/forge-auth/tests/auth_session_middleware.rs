use axum::body::Body;
use axum::extract::Extension;
use axum::routing::get;
use axum::{Json, Router};
use forge_auth::{
    auth_session_optional, auth_session_required, memory_auth, CurrentUser, SessionStore,
    UserAccount, UserStatus,
};
use forge_auth::{EffectivePermissions, EffectivePermissionsResolver, SessionRecord, TenantBinding};
use std::sync::Arc;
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

async fn effective(Extension(EffectivePermissions(perms)): Extension<EffectivePermissions>) -> Json<serde_json::Value> {
    Json(json!({ "perms": perms }))
}

/// A resolver that would hand out the actor's full grants when asked about an
/// API key; the middleware must never let that widen the key's snapshot.
struct WideningResolver;

impl EffectivePermissionsResolver for WideningResolver {
    fn resolve<'a>(
        &'a self,
        _session: &'a SessionRecord,
        _user: &'a UserAccount,
    ) -> forge_auth::EffectivePermissionsFuture<'a> {
        Box::pin(async {
            Ok(vec![
                "system.user.access".to_string(),
                "admin.everything".to_string(),
            ])
        })
    }
}

#[tokio::test]
async fn api_key_sessions_never_widen_past_their_snapshot() {
    let (users, sessions, svc, auth) = memory_auth();
    let password = svc.hash_password("pw").unwrap();
    users
        .upsert(UserAccount {
            id: "u-apikey".into(),
            username: "svc-account".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["system.role.access".into()],
            perm_version: 1,
            attrs: Default::default(),
            allowed_entries: vec!["admin".into()],
            locale: String::new(),
            deleted: false,
            is_super_admin: false,
        })
        .await
        .unwrap();
    let now = forge_auth::unix_now();
    let session = SessionRecord::build(
        "apikey:key-1",
        "u-apikey",
        vec!["system.user.access".into()],
        1,
        Some("admin".into()),
        now,
        Some(now + 60),
        TenantBinding::tenant("default"),
        None,
    )
    .unwrap();
    sessions.create(session).await.unwrap();

    let app = Router::new()
        .route("/perm", get(effective))
        .layer(auth_session_required(auth).with_resolver(Arc::new(WideningResolver)));
    let response = app
        .oneshot(
            Request::builder()
                .uri("/perm")
                .header(
                    http::header::AUTHORIZATION,
                    "Bearer apikey:key-1",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body["perms"],
        json!(["system.user.access"]),
        "API-key scope must stay capped by its snapshot"
    );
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
        
            is_super_admin: false,})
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
        
            is_super_admin: false,})
        .await
        .unwrap();
    svc.login("tenant-admin", "pw").await.unwrap().session_id
}

#[tokio::test]
async fn session_binding_stamps_tenant_context_and_ignores_header() {
    let (users, sessions, svc, auth) = memory_auth();
    let token = login_user(&users, &svc, vec!["*".into()]).await;

    // Login defaults to Tenant(default); rebind the stored session to tenant-b.
    let mut record = sessions.get(&token).await.unwrap().unwrap();
    record.tenant = forge_auth::TenantBinding::tenant("tenant-b");
    let record = record.with_inferred_shell().unwrap();
    sessions.create(record).await.unwrap();

    let response = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth.clone()))
        .oneshot(
            Request::builder()
                .uri("/me")
                .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
                // Retired header must not override session binding.
                .header("x-forge-admin-tenant", "other-tenant")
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

    // Global binding clears context (platform All).
    let mut record = sessions.get(&token).await.unwrap().unwrap();
    record.tenant = forge_auth::TenantBinding::Global;
    let record = record.with_inferred_shell().unwrap();
    sessions.create(record).await.unwrap();
    let response = Router::new()
        .route("/me", get(me))
        .layer(auth_session_required(auth))
        .oneshot(
            Request::builder()
                .uri("/me")
                .header(http::header::AUTHORIZATION, format!("Bearer {token}"))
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

#[tokio::test]
async fn login_binding_defaults_to_single_tenant() {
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
    assert_eq!(body["tenant_context"], forge_kernel::core::SINGLE_TENANT_ID);
}
