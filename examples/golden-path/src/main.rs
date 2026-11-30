//! Golden path: login   Refine-shaped CRUD   field/data scope   access check.
//!
//! ```text
//! cargo run -p golden-path
//! # optional Postgres (Scope   SQL):
//! FORGE_DATABASE_URL=postgres://... cargo run -p golden-path --features postgres
//! # generate more resources:
//! cargo run -p forge-cli -- generate resource Product --out examples/golden-path
//! ```

mod resources;

use forge_admin_runtime::{
    mount_access_check, mount_audit_log, mount_resource_crud, notes_resource, AdminRuntime,
    AuditSink, MemoryAuditLog, MemoryJsonStore, MemoryNotesStore, PermissionPolicy,
};
#[cfg(feature = "postgres")]
use forge_admin_runtime::{ColumnType, PgAuditLog, TableResourceProvider};
use forge_auth::{
    shared_auth, AuthGateway, AuthService, AuthSessionMiddleware, CurrentUser, MemorySessionStore,
    MemoryUserDirectory, UserAccount, UserStatus,
};
use forge_kernel::core::AttrMap;
use forge_kernel::di::ContainerBuilder;
use forge_obs::install_fmt;
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, HandlerFnBody, HttpListenConfig, Inject, Json,
    Method, OpenApiBuilder, OpenApiInfo, OperationDoc, RateLimitMiddleware, RequestIdMiddleware,
    Router, SecurityHeadersMiddleware, TracingAccessLog,
};
use forge_web_axum::{serve, ForgeAxumState};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[derive(Clone)]
struct OpenApiDoc(serde_json::Value);

#[derive(Deserialize)]
struct LoginIn {
    username: String,
    password: String,
    entry: Option<String>,
}

#[derive(Serialize)]
struct LoginOut {
    token: String,
    expires_at: Option<u64>,
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "service": "golden-path" }))
}

async fn openapi(Inject(doc): Inject<OpenApiDoc>) -> Json<serde_json::Value> {
    Json(doc.0.clone())
}

async fn login(
    Inject(auth): Inject<dyn AuthGateway>,
    Json(input): Json<LoginIn>,
) -> Result<Json<LoginOut>, forge_web::WebError> {
    let session = auth
        .login_with_entry(&input.username, &input.password, input.entry.as_deref())
        .await
        .map_err(forge_web::WebError::from)?;
    Ok(Json(LoginOut {
        token: session.session_id,
        expires_at: session.expires_at_unix,
    }))
}

async fn me(user: CurrentUser) -> Json<serde_json::Value> {
    let mut attrs = serde_json::Map::new();
    for (k, v) in user.identity.attrs.iter() {
        attrs.insert(k.to_string(), serde_json::json!(v));
    }
    Json(serde_json::json!({
        "id": user.user.id,
        "name": user.user.username,
        "entry": user.identity.entry.as_ref().map(|e| e.0.as_str()),
        "attrs": attrs,
        "permissions": user.user.permissions,
    }))
}

async fn logout(
    user: CurrentUser,
    Inject(auth): Inject<dyn AuthGateway>,
) -> Result<Json<serde_json::Value>, forge_web::WebError> {
    auth.logout(&user.session_id)
        .await
        .map_err(forge_web::WebError::from)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn seed_users(auth: &AuthService<MemoryUserDirectory, MemorySessionStore>) {
    let users = auth.users();
    let full = vec![
        "notes.access".into(),
        "notes.create".into(),
        "notes.update".into(),
        "notes.delete".into(),
        "notes.publish".into(),
        "notes.field.internal_score".into(),
        "notes.scope.all".into(),
        "orders.access".into(),
        "orders.create".into(),
        "orders.update".into(),
        "orders.delete".into(),
        "orders.scope.all".into(),
        "audit.read".into(),
    ];
    for (id, username, password, perms, site, entries) in [
        (
            "ops",
            "ops",
            "ops",
            full.clone(),
            None,
            vec!["admin".into(), "console-a".into()],
        ),
        (
            "alice",
            "alice",
            "alice",
            vec![
                "notes.access".into(),
                "notes.create".into(),
                "notes.update".into(),
                "notes.delete".into(),
                "notes.publish".into(),
                "orders.access".into(),
                "orders.create".into(),
                "orders.update".into(),
                "orders.delete".into(),
            ],
            Some("east"),
            vec!["console-a".into()],
        ),
        (
            "bob",
            "bob",
            "bob",
            vec!["notes.access".into(), "orders.access".into()],
            Some("west"),
            vec!["console-a".into()],
        ),
    ] {
        let mut attrs = AttrMap::new();
        if let Some(site) = site {
            attrs = attrs.set("site", site);
        }
        users
            .upsert(UserAccount {
                id: id.into(),
                username: username.into(),
                password: auth.hash_password(password).unwrap(),
                status: UserStatus::Active,
                permissions: perms,
                perm_version: 1,
                deleted: false,
                attrs,
                allowed_entries: entries,
                locale: "zh-CN".into(),
            })
            .await
            .unwrap();
    }
}

async fn build_notes_provider() -> Arc<dyn forge_admin_runtime::ResourceDataProvider> {
    #[cfg(feature = "postgres")]
    {
        if let Ok(url) = std::env::var("FORGE_DATABASE_URL") {
            if !url.is_empty() {
                return pg_notes_provider(&url).await;
            }
        }
    }
    let store = Arc::new(MemoryNotesStore::new());
    store.insert_with_attrs("n1", "alice", "East note", false, &[("site", "east")]);
    store.insert_with_attrs("n2", "bob", "West note", false, &[("site", "west")]);
    store.insert_with_attrs("n3", "x", "Central", false, &[("site", "central")]);
    store
}

#[cfg(feature = "postgres")]
async fn pg_notes_provider(url: &str) -> Arc<dyn forge_admin_runtime::ResourceDataProvider> {
    use forge_data::{Executor, Migration, Migrator, Statement, Value};
    use forge_data_postgres::{PgDatabase, PgMigrationStore};

    let pg = PgDatabase::connect(url).await.expect("postgres connect");
    let store = PgMigrationStore::new(pg.clone());
    let migrator = Migrator::new(vec![Migration::new(
        1,
        "notes",
        "CREATE TABLE IF NOT EXISTS notes (
            id TEXT PRIMARY KEY,
            owner_id TEXT NOT NULL,
            title TEXT NOT NULL,
            published BOOLEAN NOT NULL DEFAULT false,
            site TEXT NOT NULL,
            internal_score INT NOT NULL DEFAULT 0
        )",
    )])
    .expect("migrator");
    migrator.up(&store).await.expect("migrate");

    for (id, owner, title, site) in [
        ("n1", "alice", "East note", "east"),
        ("n2", "bob", "West note", "west"),
        ("n3", "x", "Central", "central"),
    ] {
        let _ = pg
            .execute(Statement::new(
                "INSERT INTO notes (id, owner_id, title, published, site, internal_score)
                 VALUES ($1, $2, $3, false, $4, 0)
                 ON CONFLICT (id) DO NOTHING",
                vec![
                    Value::String(id.into()),
                    Value::String(owner.into()),
                    Value::String(title.into()),
                    Value::String(site.into()),
                ],
            ))
            .await;
    }

    println!("golden-path: using Postgres TableResourceProvider (Scope   SQL)");
    let db: Arc<dyn Executor> = Arc::new(pg);
    Arc::new(
        TableResourceProvider::new(
            db,
            "notes",
            "id",
            [
                "id",
                "owner_id",
                "title",
                "published",
                "site",
                "internal_score",
            ],
        )
        .with_column_types([
            ("published", ColumnType::Bool),
            ("internal_score", ColumnType::Int),
        ]),
    )
}

async fn build_audit_sink() -> Arc<dyn AuditSink> {
    #[cfg(feature = "postgres")]
    {
        if let Ok(url) = std::env::var("FORGE_DATABASE_URL") {
            if !url.is_empty() {
                let db = forge_data_postgres::PgDatabase::connect(&url)
                    .await
                    .expect("postgres connect for audit");
                let audit = Arc::new(PgAuditLog::new(db));
                audit.ensure_schema().await.expect("audit schema");
                println!("golden-path: using PgAuditLog");
                return audit;
            }
        }
    }
    MemoryAuditLog::shared()
}

#[tokio::main]
async fn main() {
    install_fmt();

    let users = Arc::new(MemoryUserDirectory::new());
    let sessions = Arc::new(MemorySessionStore::new());
    let auth_svc =
        AuthService::new(users, sessions).with_session_ttl(Duration::from_secs(60 * 60 * 12));
    seed_users(&auth_svc).await;
    let auth = shared_auth(auth_svc);

    let notes = build_notes_provider().await;
    let audit = build_audit_sink().await;
    let mut admin_rt =
        AdminRuntime::new(PermissionPolicy::new().scope_by_attr("site")).with_audit(audit);
    // Entry gate (ADR-010): notes only on console-a / admin (ops uses admin).
    admin_rt.register(notes_resource().entries(["console-a", "admin"]), notes);

    // forge:wire-register
    // Generated by: cargo run -p forge-cli -- generate resource Order --out examples/golden-path
    let orders = Arc::new(MemoryJsonStore::new());
    orders.insert_json(
        "o1",
        json!({"id":"o1","title":"East order","qty":2,"owner_id":"alice","site":"east"}),
    );
    orders.insert_json(
        "o2",
        json!({"id":"o2","title":"West order","qty":1,"owner_id":"bob","site":"west"}),
    );
    resources::orders::register(&mut admin_rt, orders);

    let admin: AppAdmin = Arc::new(admin_rt);

    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .get("/auth/me", HandlerFn::new(me))
        .post("/auth/logout", HandlerFn::new(logout))
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/notes",
            "notes",
        ))
        // forge:wire-routes
        .merge(mount_resource_crud::<PermissionPolicy>(
            "/admin/orders",
            resources::orders::RESOURCE_ID,
        ))
        .merge(mount_access_check::<PermissionPolicy>())
        .merge(mount_audit_log::<PermissionPolicy>());

    // Login-only rate limit (shared key falls back to "anonymous" without proxy headers).
    let login_routes = Router::new()
        .layer(Arc::new(RateLimitMiddleware::new(
            30,
            Duration::from_secs(60),
        )))
        .post("/auth/login", HandlerFnBody::new(login));

    let api = Router::new()
        .layer(Arc::new(AccessLogMiddleware::new(Arc::new(
            TracingAccessLog,
        ))))
        .layer(Arc::new(RequestIdMiddleware::new()))
        .layer(Arc::new(CorsMiddleware::new()))
        .layer(Arc::new(SecurityHeadersMiddleware::new()))
        .get("/health", HandlerFn::new(health))
        .merge(login_routes)
        .nest("", protected);

    let openapi_value = OpenApiBuilder::new(
        OpenApiInfo::new("golden-path", "0.1.0")
            .description("Login   CRUD   access   audit (time-to-first-CRUD)"),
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
        "/admin/notes",
        OperationDoc::new()
            .summary("List notes")
            .description("Supports _start/_end/_sort/_order and equality field filters")
            .tag("admin")
            .bearer_auth()
            .refine_list_query()
            .query_param("title", "Equality filter example")
            .query_param("site", "Equality filter example"),
    )
    .operation(
        Method::GET,
        "/admin/orders",
        OperationDoc::new()
            .summary("List orders")
            .tag("admin")
            .bearer_auth()
            .refine_list_query(),
    )
    .operation(
        Method::GET,
        "/admin/access",
        OperationDoc::new()
            .summary("Refine access check")
            .tag("admin")
            .bearer_auth(),
    )
    .operation(
        Method::GET,
        "/admin/audit",
        OperationDoc::new()
            .summary("Recent write audit")
            .tag("admin")
            .bearer_auth(),
    )
    .build(&api);

    let router = api.get("/openapi.json", HandlerFn::new(openapi));

    let mut b = ContainerBuilder::new();
    b.bind::<dyn AuthGateway>(move || Ok(auth.clone())).unwrap();
    b.singleton::<AppAdmin>(move || Ok(admin.clone())).unwrap();
    b.singleton::<OpenApiDoc>(move || Ok(OpenApiDoc(openapi_value.clone())))
        .unwrap();
    let container = b.build().unwrap();

    let state = ForgeAxumState::new(container, router);
    // Prefer env when set; otherwise pin 3010 so README curls match.
    let listen = HttpListenConfig::from_env_or("127.0.0.1", 3010)
        .unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3010));
    let addr = listen.socket_addr().expect("listen addr");
    println!("golden-path on http://{addr}");
    println!("OpenAPI: http://{addr}/openapi.json");
    println!("Refine REST: /admin/notes /admin/orders  Access: /admin/access  Audit: /admin/audit");
    println!(
        "login: POST /auth/login {{\"username\":\"alice\",\"password\":\"alice\",\"entry\":\"console-a\"}}"
    );
    println!("entry not on user allowlist (e.g. admin)   Forbidden entry_not_allowed");
    println!("Authorization: Bearer <token>");
    serve(addr, state).await.expect("serve");
}
