//! Task 26: CRM HTTP create/edit through Admin CRUD routes.

#![cfg(feature = "crm")]

use axum::body::Body;
use axum::response::Response;
use axum::Router;
use forge_admin_runtime::{
    mount_resource_crud, AdminRuntime, MemoryKvProvider, PermissionPolicy, ResourceDataProvider,
};
use forge_auth::{
    auth_session_required, shared_auth, AuthService, MemorySessionStore, MemoryUserDirectory,
    UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_data::MemoryDatabase;
use forge_kernel::core::AttrMap;
use forge_module_crm::resource_definitions;
use http::{Request, StatusCode};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

type SharedAdmin = Arc<AdminRuntime<PermissionPolicy>>;

struct Fixture {
    router: Router,
    session: String,
}

async fn fixture() -> Fixture {
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let svc = AuthService::new(users.clone(), sessions);
    let password = svc.hash_password("secret").unwrap();
    users
        .upsert(UserAccount {
            id: "admin".into(),
            username: "admin".into(),
            password,
            status: UserStatus::Active,
            permissions: vec![
                "customers.access".into(),
                "customers.create".into(),
                "customers.update".into(),
                "opportunities.access".into(),
                "opportunities.create".into(),
                "opportunities.update".into(),
            ],
            perm_version: 1,
            deleted: false,
            // Row access is role attrs (`data_scope=all`); permissions only gate actions.
            attrs: AttrMap::new().set("data_scope", "all"),
            allowed_entries: vec!["admin".into()],
            locale: "en-US".into(),

            is_platform_admin: false,
        })
        .await
        .unwrap();
    let auth = shared_auth(svc);
    let session = auth
        .login_with_entry("admin", "secret", Some("admin"))
        .await
        .unwrap()
        .session_id;

    let mut runtime = AdminRuntime::new(PermissionPolicy::new());
    for spec in resource_definitions() {
        let provider: Arc<dyn ResourceDataProvider> =
            Arc::new(MemoryKvProvider::new(MemoryDatabase::new()));
        runtime.register(spec, provider).expect("register crm");
    }
    let admin: SharedAdmin = Arc::new(runtime);

    let crud = Router::new()
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/customers",
            "customers",
        ))
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/opportunities",
            "opportunities",
        ))
        .with_state(admin);

    let router = Router::new().merge(crud).layer(auth_session_required(auth));

    Fixture { router, session }
}

async fn call(router: &Router, method: &str, path: &str, cookie: &str, body: Value) -> Response {
    let bytes = if body.is_null() {
        Vec::new()
    } else {
        serde_json::to_vec(&body).unwrap()
    };
    let mut builder = Request::builder().method(method).uri(path).header(
        http::header::COOKIE,
        format!("{SESSION_COOKIE_NAME}={cookie}"),
    );
    if !bytes.is_empty() {
        builder = builder.header(http::header::CONTENT_TYPE, "application/json");
    }
    let req = builder.body(Body::from(bytes)).unwrap();
    router.clone().oneshot(req).await.unwrap()
}

async fn body_json(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}

#[tokio::test]
async fn http_create_and_edit_customer() {
    let fx = fixture().await;

    let create_body = json!({
        "id": "c-http-1",
        "name": "HTTP Co",
        "status": "active",
        "industry": "saas",
    });
    let created = call(
        &fx.router,
        "POST",
        "/admin/customers",
        &fx.session,
        create_body,
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let data = body_json(created).await["data"].clone();
    assert_eq!(data["name"], "HTTP Co");
    assert_eq!(data["status"], "active");

    let patch = json!({
        "id": "c-http-1",
        "name": "HTTP Co Renamed",
        "status": "inactive",
        "industry": "saas",
        "version": data["version"],
    });
    let updated = call(
        &fx.router,
        "PATCH",
        "/admin/customers/c-http-1",
        &fx.session,
        patch,
    )
    .await;
    assert_eq!(updated.status(), StatusCode::OK);
    let edited = body_json(updated).await["data"].clone();
    assert_eq!(edited["name"], "HTTP Co Renamed");
    assert_eq!(edited["status"], "inactive");
}

#[tokio::test]
async fn http_create_opportunity_uses_title_and_stage() {
    let fx = fixture().await;

    let _ = call(
        &fx.router,
        "POST",
        "/admin/customers",
        &fx.session,
        json!({
            "id": "c-opp",
            "name": "Parent",
            "status": "active",
        }),
    )
    .await;

    let body = json!({
        "id": "opp-http-1",
        "customer_id": "c-opp",
        "title": "Annual renew",
        "stage": "propose",
        "amount": 42,
    });
    let created = call(
        &fx.router,
        "POST",
        "/admin/opportunities",
        &fx.session,
        body,
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let data = body_json(created).await["data"].clone();
    assert_eq!(data["title"], "Annual renew");
    assert_eq!(data["stage"], "propose");
    assert!(data.get("name").is_none() || data["name"].is_null());

    let bad = call(
        &fx.router,
        "POST",
        "/admin/opportunities",
        &fx.session,
        json!({
            "id": "opp-bad",
            "customer_id": "c-opp",
            "title": "Nope",
            "stage": "lead",
            "amount": 1,
        }),
    )
    .await;
    assert!(
        bad.status().is_client_error(),
        "invalid stage must fail, got {} {:?}",
        bad.status(),
        body_json(bad).await
    );
}
