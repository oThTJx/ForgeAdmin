//! Task 26: CRM HTTP create/edit through Admin CRUD routes.

#![cfg(feature = "crm")]

use forge_admin_runtime::{
    mount_resource_crud, AdminRuntime, MemoryKvProvider, PermissionPolicy, ResourceDataProvider,
};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus, SESSION_COOKIE_NAME,
};
use forge_data::MemoryDatabase;
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_module_crm::resource_definitions;
use forge_web::{execute_request, RequestParts, Router};
use http::{HeaderMap, HeaderValue, Method, StatusCode};
use serde_json::{json, Value};
use std::sync::Arc;

type SharedAdmin = Arc<AdminRuntime<PermissionPolicy>>;

struct Fixture {
    container: forge_kernel::di::Container,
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
                "customers.scope.all".into(),
                "opportunities.access".into(),
                "opportunities.create".into(),
                "opportunities.update".into(),
                "opportunities.scope.all".into(),
            ],
            perm_version: 1,
            deleted: false,
            attrs: AttrMap::new(),
            allowed_entries: vec!["admin".into()],
            locale: "en-US".into(),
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

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<SharedAdmin>(move || Ok(admin.clone()))
        .unwrap();
    let container = b.build().unwrap();

    let router = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/customers",
            "customers",
        ))
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/opportunities",
            "opportunities",
        ));

    Fixture {
        container,
        router,
        session,
    }
}

fn env(
    container: &forge_kernel::di::Container,
    method: Method,
    path: &str,
    cookie: &str,
    body: bytes::Bytes,
) -> forge_web::RequestEnv {
    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::COOKIE,
        HeaderValue::from_str(&format!("{SESSION_COOKIE_NAME}={cookie}")).unwrap(),
    );
    if !body.is_empty() {
        headers.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
    }
    let scope = container.create_scope().unwrap();
    forge_web::RequestEnv::new(
        RequestParts {
            method,
            uri: path.parse().unwrap(),
            headers,
            path_params: Default::default(),
            peer: None,
        },
        body,
        container.clone(),
        scope,
    )
}

fn body_json(response: &forge_web::WebResponse) -> Value {
    match &response.body {
        forge_web::ResponseBody::Bytes(b) => serde_json::from_slice(b).unwrap_or_default(),
        _ => Value::Null,
    }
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
    let created = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/customers",
            &fx.session,
            bytes::Bytes::from(serde_json::to_vec(&create_body).unwrap()),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{:?}", body_json(&created));
    let data = body_json(&created)["data"].clone();
    assert_eq!(data["name"], "HTTP Co");
    assert_eq!(data["status"], "active");

    let patch = json!({
        "id": "c-http-1",
        "name": "HTTP Co Renamed",
        "status": "inactive",
        "industry": "saas",
        "version": data["version"],
    });
    let updated = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::PATCH,
            "/admin/customers/c-http-1",
            &fx.session,
            bytes::Bytes::from(serde_json::to_vec(&patch).unwrap()),
        ),
    )
    .await;
    assert_eq!(updated.status, StatusCode::OK, "{:?}", body_json(&updated));
    let edited = body_json(&updated)["data"].clone();
    assert_eq!(edited["name"], "HTTP Co Renamed");
    assert_eq!(edited["status"], "inactive");
}

#[tokio::test]
async fn http_create_opportunity_uses_title_and_stage() {
    let fx = fixture().await;

    // Parent customer first.
    let _ = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/customers",
            &fx.session,
            bytes::Bytes::from(
                serde_json::to_vec(&json!({
                    "id": "c-opp",
                    "name": "Parent",
                    "status": "active",
                }))
                .unwrap(),
            ),
        ),
    )
    .await;

    let body = json!({
        "id": "opp-http-1",
        "customer_id": "c-opp",
        "title": "Annual renew",
        "stage": "propose",
        "amount": 42,
    });
    let created = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/opportunities",
            &fx.session,
            bytes::Bytes::from(serde_json::to_vec(&body).unwrap()),
        ),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{:?}", body_json(&created));
    let data = body_json(&created)["data"].clone();
    assert_eq!(data["title"], "Annual renew");
    assert_eq!(data["stage"], "propose");
    assert!(data.get("name").is_none() || data["name"].is_null());

    let bad = execute_request(
        &fx.container,
        &fx.router,
        env(
            &fx.container,
            Method::POST,
            "/admin/opportunities",
            &fx.session,
            bytes::Bytes::from(
                serde_json::to_vec(&json!({
                    "id": "opp-bad",
                    "customer_id": "c-opp",
                    "title": "Nope",
                    "stage": "lead",
                    "amount": 1,
                }))
                .unwrap(),
            ),
        ),
    )
    .await;
    assert!(
        bad.status.is_client_error(),
        "invalid stage must fail, got {} {:?}",
        bad.status,
        body_json(&bad)
    );
}
