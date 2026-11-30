//! Forge Admin host — assembles compile-time plugins into one product API.

use forge_admin::{AdminRuntime, AuditSink, MemoryAuditLog, PermissionPolicy};
use forge_auth::{
    default_hasher, shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, MemorySessionStore,
    MemoryUserDirectory, PasswordHasher, SharedAuth, UserAccount, UserStatus,
};
use forge_di::ContainerBuilder;
use forge_jobs::MemoryJobQueue;
use forge_module::ModuleAppBuilder;
use forge_obs::install_fmt;
use forge_plugin_api::take_admin_bag;
use forge_plugin_orders::OrdersPlugin;
use forge_plugin_storage::{SharedStorage, StoragePlugin, StorageState};
use forge_plugin_system::{
    apply_menu_seeds, public_routes, DeptRecord, RoleRecord, SharedCatalog, SharedHasher,
    SharedInvalidation, SharedSessions, SharedUsers, SystemCatalog, SystemPlugin, UserProfileExtra,
};
use forge_plugin_task::{JobAdminState, SharedJobAdmin, TaskPlugin};
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, HttpListenConfig, Inject, Json, Method,
    OpenApiBuilder, OpenApiInfo, OperationDoc, RateLimitMiddleware, RequestIdMiddleware, Router,
    SecurityHeadersMiddleware, TracingAccessLog,
};
use forge_web_axum::{serve, ForgeAxumState};
use std::sync::Arc;
use std::time::Duration;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[derive(Clone)]
struct OpenApiDoc(serde_json::Value);

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "service": "forge-admin" }))
}

async fn openapi(Inject(doc): Inject<OpenApiDoc>) -> Json<serde_json::Value> {
    Json(doc.0.clone())
}

async fn seed_admin(
    users: &MemoryUserDirectory,
    catalog: &SystemCatalog,
    hasher: &dyn PasswordHasher,
) {
    let role_id = "role-admin".to_string();
    catalog.save_role(RoleRecord {
        id: role_id.clone(),
        name: "Administrator".into(),
        permissions: vec!["*".into()],
        menu_ids: Vec::new(),
        remark: Some("seed".into()),
    });
    catalog.save_dept(DeptRecord {
        id: "root".into(),
        parent_id: None,
        name: "总部".into(),
        sort: 0,
        status: "active".into(),
    });
    let admin_id = "admin".to_string();
    let password = hasher.hash("admin123").expect("hash");
    users
        .upsert(UserAccount {
            id: admin_id.clone(),
            username: "admin".into(),
            password,
            status: UserStatus::Active,
            permissions: vec!["*".into()],
            perm_version: 1,
            deleted: false,
            attrs: forge_core::AttrMap::new(),
            allowed_entries: vec!["admin".into()],
        })
        .await
        .expect("seed admin");
    catalog.set_user_extra(
        &admin_id,
        UserProfileExtra {
            role_ids: vec![role_id],
            dept_id: Some("root".into()),
        },
    );
}

#[tokio::main]
async fn main() {
    install_fmt();

    let catalog = SystemCatalog::shared();
    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let hasher = default_hasher();
    let auth_svc = AuthService::new(users.clone(), sessions.clone())
        .with_hasher(hasher.clone())
        .with_session_ttl(Duration::from_secs(60 * 60 * 12));
    let invalidation: SharedInvalidation = Arc::new(auth_svc.clone());
    let auth: SharedAuth = shared_auth(auth_svc);

    let job_admin = Arc::new(JobAdminState::new(Arc::new(MemoryJobQueue::new())));
    let storage = Arc::new(StorageState::new(
        std::env::var("FORGE_STORAGE_DIR").unwrap_or_else(|_| "./data/files".into()),
    ));

    let orders = OrdersPlugin::default();
    let mut module_app = ModuleAppBuilder::new()
        .module(SystemPlugin)
        .module(TaskPlugin)
        .module(StoragePlugin)
        .module(orders)
        .build()
        .expect("assemble plugins");
    module_app.start().await.expect("start plugins");

    let mut bag = take_admin_bag(module_app.contributions_mut()).expect("AdminPluginBag");
    apply_menu_seeds(&catalog, &bag.menu_seeds);
    seed_admin(users.as_ref(), catalog.as_ref(), hasher.as_ref()).await;

    let audit: Arc<dyn AuditSink> = MemoryAuditLog::shared();
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new()).with_audit(audit);
    for contrib in bag.resources.drain(..) {
        admin_rt.register(contrib.definition, contrib.provider);
    }
    let admin: AppAdmin = Arc::new(admin_rt);

    let permission_codes = Arc::new(bag.permission_codes.clone());
    let users_dyn: SharedUsers = users.clone();
    let sessions_dyn: SharedSessions = sessions.clone();
    let hasher_bind: SharedHasher = hasher.clone();

    // nest (not merge): RateLimit must stay on login routes only.
    // forge-web Router::merge also extends middleware onto the parent.
    let login_routes = Router::new()
        .layer(Arc::new(RateLimitMiddleware::new(
            120,
            Duration::from_secs(60),
        )))
        .merge(public_routes());

    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .merge(std::mem::take(&mut bag.routes));

    let api = Router::new()
        .layer(Arc::new(AccessLogMiddleware::new(Arc::new(
            TracingAccessLog,
        ))))
        .layer(Arc::new(RequestIdMiddleware::new()))
        .layer(Arc::new(CorsMiddleware::new()))
        .layer(Arc::new(SecurityHeadersMiddleware::new()))
        .get("/health", HandlerFn::new(health))
        .nest("", login_routes)
        .nest("", protected);

    let openapi_value = OpenApiBuilder::new(
        OpenApiInfo::new("forge-admin", "0.1.0")
            .description("Forge Admin product host (plugin-assembled)"),
    )
    .with_bearer_auth()
    .with_error_envelope()
    .operation(
        Method::GET,
        "/health",
        OperationDoc::new().summary("Health").tag("ops"),
    )
    .operation(
        Method::POST,
        "/auth/login",
        OperationDoc::new().summary("Login").tag("auth"),
    )
    .operation(
        Method::GET,
        "/admin/menus/tree",
        OperationDoc::new()
            .summary("Visible menu tree")
            .tag("system")
            .bearer_auth(),
    )
    .build(&api);

    let router = api.get("/openapi.json", HandlerFn::new(openapi));

    let mut b = ContainerBuilder::new();
    let auth_for_gateway = auth.clone();
    let auth_for_shared = auth.clone();
    b.bind::<dyn AuthGateway>(move || Ok(auth_for_gateway.clone()))
        .unwrap();
    b.singleton::<SharedAuth>(move || Ok(auth_for_shared.clone()))
        .unwrap();
    b.singleton::<SharedCatalog>(move || Ok(catalog.clone()))
        .unwrap();
    b.singleton::<SharedUsers>(move || Ok(users_dyn.clone()))
        .unwrap();
    b.singleton::<SharedSessions>(move || Ok(sessions_dyn.clone()))
        .unwrap();
    b.singleton::<SharedHasher>(move || Ok(hasher_bind.clone()))
        .unwrap();
    b.singleton::<SharedInvalidation>(move || Ok(invalidation.clone()))
        .unwrap();
    b.singleton::<AppAdmin>(move || Ok(admin.clone())).unwrap();
    b.singleton::<Arc<Vec<String>>>(move || Ok(permission_codes.clone()))
        .unwrap();
    b.singleton::<SharedJobAdmin>(move || Ok(job_admin.clone()))
        .unwrap();
    b.singleton::<SharedStorage>(move || Ok(storage.clone()))
        .unwrap();
    b.singleton::<OpenApiDoc>(move || Ok(OpenApiDoc(openapi_value.clone())))
        .unwrap();
    let container = b.build().unwrap();

    let state = ForgeAxumState::new(container, router);
    let listen = HttpListenConfig::from_env_or("127.0.0.1", 3020)
        .unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3020));
    let addr = listen.socket_addr().expect("listen addr");
    println!("Forge Admin on http://{addr}");
    println!("OpenAPI: http://{addr}/openapi.json");
    println!(
        "login: POST /auth/login {{\"username\":\"admin\",\"password\":\"admin123\",\"entry\":\"admin\"}}"
    );
    serve(addr, state).await.expect("serve");
}
