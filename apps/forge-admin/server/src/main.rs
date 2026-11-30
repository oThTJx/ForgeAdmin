//! Forge Admin host — assembles compile-time plugins into one product API.

use forge_admin::{
    AdminRuntime, AuditSink, ColumnType, PermissionPolicy, PgAuditLog, ResourceDataProvider,
    TableResourceProvider,
};
use forge_auth::{
    default_hasher, shared_auth, AuthGateway, AuthService, AuthSessionMiddleware,
    DirectoryJobActorValidator, PasswordHasher, PgSessionStore, PgUserDirectory, SharedAuth,
    UserAccount, UserDirectory, UserStatus,
};
use forge_core::Cancellation;
use forge_data::{Executor, Statement};
use forge_data_postgres::PgDatabase;
use forge_di::ContainerBuilder;
use forge_jobs::{
    JobDefinition, JobEnvelope, JobFuture, JobHandler, JobInvokeContext, JobPrincipal, JobQueue,
    JobRegistry, JobWorker, PgJobQueue, ScheduleSpec,
};
use forge_module::ModuleAppBuilder;
use forge_obs::install_fmt;
use forge_plugin_api::take_admin_bag;
use forge_plugin_orders::OrdersPlugin;
use forge_plugin_storage::{
    PgFileStore, SharedStorage, StorageConfig, StoragePlugin, StorageState,
};
use forge_plugin_system::{
    apply_menu_seeds, public_routes, CatalogStore, DeptRecord, PgCatalog, RoleRecord,
    SharedCatalog, SharedHasher, SharedInvalidation, SharedSessions, SharedUsers, SystemPlugin,
    UserProfileExtra,
};
use forge_plugin_task::{
    JobAdminState, PgScheduleStore, ScheduleStore, SharedJobAdmin, TaskPlugin,
};
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, HttpListenConfig, Inject, Json, Method,
    OpenApiBuilder, OpenApiInfo, OperationDoc, RateLimitMiddleware, RequestIdMiddleware, Router,
    SecurityHeadersMiddleware, TracingAccessLog, WebResponse,
};
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use std::sync::Arc;
use std::time::Duration;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

#[derive(Clone)]
struct OpenApiDoc(serde_json::Value);

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "service": "forge-admin" }))
}

#[derive(Clone)]
struct DbPing(PgDatabase);

/// Readiness: 200 when the database answers, 503 otherwise.
async fn ready(Inject(ping): Inject<DbPing>) -> WebResponse {
    let ok = ping.0.ping().await.is_ok();
    let status = if ok {
        http::StatusCode::OK
    } else {
        http::StatusCode::SERVICE_UNAVAILABLE
    };
    WebResponse::json(status, &serde_json::json!({ "ready": ok }))
        .unwrap_or_else(|_| WebResponse::new(status))
}

/// Ctrl-C or SIGTERM (Unix) — triggers graceful shutdown.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let terminate = async {
            match signal(SignalKind::terminate()) {
                Ok(mut sig) => {
                    sig.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn openapi(Inject(doc): Inject<OpenApiDoc>) -> Json<serde_json::Value> {
    Json(doc.0.clone())
}

/// Sample registered job so the queue has at least one executable handler.
struct EchoJob;

impl JobHandler for EchoJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tracing::info!(job_id = %ctx.job.job_id, attempt = ctx.job.attempt, "demo.echo ran");
            Ok(serde_json::json!({ "echo": ctx.payload }))
        })
    }
}

/// Idempotent bootstrap: create the admin role/dept/user only when missing, so
/// restarts never clobber operator edits.
async fn seed_admin(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
) -> Result<(), String> {
    let role_id = "role-admin".to_string();
    if catalog.get_role(role_id.clone()).await?.is_none() {
        catalog
            .save_role(RoleRecord {
                id: role_id.clone(),
                name: "Administrator".into(),
                permissions: vec!["*".into()],
                menu_ids: Vec::new(),
                remark: Some("seed".into()),
            })
            .await?;
    }
    if catalog.get_dept("root".into()).await?.is_none() {
        catalog
            .save_dept(DeptRecord {
                id: "root".into(),
                parent_id: None,
                name: "总部".into(),
                sort: 0,
                status: "active".into(),
            })
            .await?;
    }

    let admin_id = "admin".to_string();
    if users
        .find_by_id(&admin_id)
        .await
        .map_err(|e| e.to_string())?
        .is_none()
    {
        let seed_password =
            std::env::var("FORGE_ADMIN_PASSWORD").unwrap_or_else(|_| "admin123".into());
        if seed_password == "admin123" {
            eprintln!(
                "WARNING: admin seeded with the default password; set FORGE_ADMIN_PASSWORD before exposing this service"
            );
        }
        let password = hasher.hash(&seed_password).map_err(|e| e.to_string())?;
        users
            .save(UserAccount {
                id: admin_id.clone(),
                username: "admin".into(),
                password,
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: forge_core::AttrMap::new(),
                allowed_entries: vec!["admin".into()],
                locale: "zh-CN".into(),
            })
            .await
            .map_err(|e| e.to_string())?;
        catalog
            .set_user_extra(
                admin_id,
                UserProfileExtra {
                    role_ids: vec![role_id],
                    dept_id: Some("root".into()),
                },
            )
            .await?;
    }
    Ok(())
}

/// Install tracing. When built with `--features otel` and `FORGE_OTLP_ENDPOINT`
/// is set, export spans via OTLP; otherwise fall back to stdout/stderr fmt.
fn install_observability() {
    #[cfg(feature = "otel")]
    if let Ok(endpoint) = std::env::var("FORGE_OTLP_ENDPOINT") {
        match forge_obs::install_otlp(&endpoint) {
            Ok(()) => return,
            Err(e) => eprintln!("OTLP init failed ({e}); falling back to fmt"),
        }
    }
    install_fmt();
}

#[tokio::main]
async fn main() {
    install_observability();

    let database_url = std::env::var("FORGE_DATABASE_URL").unwrap_or_else(|_| {
        eprintln!(
            "FORGE_DATABASE_URL is required (Postgres), e.g. postgres://postgres:postgres@127.0.0.1:5432/forge"
        );
        std::process::exit(1);
    });
    let db = PgDatabase::connect(&database_url)
        .await
        .unwrap_or_else(|e| {
            eprintln!("connect Postgres failed: {e}");
            std::process::exit(1);
        });

    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let sessions = Arc::new(PgSessionStore::new(db.clone()));
    users.ensure_schema().await.expect("auth schema");
    sessions.ensure_schema().await.expect("auth schema");

    let catalog_backend = PgCatalog::new(db.clone());
    catalog_backend
        .ensure_schema()
        .await
        .expect("system schema");
    let catalog: SharedCatalog = Arc::new(catalog_backend);

    let hasher = default_hasher();
    let auth_svc = AuthService::new(users.clone(), sessions.clone())
        .with_hasher(hasher.clone())
        .with_session_ttl(Duration::from_secs(60 * 60 * 12));
    let invalidation: SharedInvalidation = Arc::new(auth_svc.clone());
    let auth: SharedAuth = shared_auth(auth_svc);

    let pg_queue = Arc::new(PgJobQueue::new(db.clone()));
    pg_queue.ensure_schema().await.expect("jobs schema");
    let job_queue: Arc<dyn JobQueue> = pg_queue;

    let mut registry = JobRegistry::new();
    registry.register(
        JobDefinition::new("demo.echo").permission("task.run"),
        Arc::new(EchoJob),
    );
    let registry = Arc::new(registry);

    // One in-process worker; PgJobQueue makes it safe across multiple instances.
    // Envelopes without an actor (scheduled) run under the system principal.
    let worker = JobWorker::new((*registry).clone(), job_queue.clone())
        .with_actor_validator(DirectoryJobActorValidator::shared(users.clone()));
    let worker_cancel = worker.cancellation().clone();
    tokio::spawn(async move {
        let system = JobPrincipal {
            permissions: vec!["*".into()],
            ..Default::default()
        };
        worker.run_forever(&system, Duration::from_secs(1)).await;
    });

    let schedule_store = Arc::new(PgScheduleStore::new(db.clone()));
    schedule_store
        .ensure_schema()
        .await
        .expect("schedule schema");
    if schedule_store
        .list()
        .await
        .map(|v| v.is_empty())
        .unwrap_or(false)
    {
        let _ = schedule_store
            .save(ScheduleSpec {
                id: "demo.echo.every-minute".into(),
                job: "demo.echo".into(),
                cron: "* * * * *".into(),
                payload: serde_json::json!({ "scheduled": true }),
                enabled: true,
            })
            .await;
    }

    // Cron scheduler (UTC): reload schedules each minute; enqueue due jobs without
    // an actor (system authority). Admin edits take effect on the next tick.
    let sched_store = schedule_store.clone();
    let sched_queue = job_queue.clone();
    let sched_cancel = Cancellation::new();
    let sched_cancel_loop = sched_cancel.clone();
    tokio::spawn(async move {
        let mut last_minute: Option<u64> = None;
        loop {
            if sched_cancel_loop.is_cancelled() {
                break;
            }
            let now = forge_auth::unix_now();
            let minute = now / 60;
            if last_minute != Some(minute) {
                last_minute = Some(minute);
                for spec in sched_store.list().await.unwrap_or_default() {
                    if !spec.enabled {
                        continue;
                    }
                    if let Ok(cron) = forge_jobs::CronSchedule::parse(&spec.cron) {
                        if cron.matches_unix(now) {
                            let _ = sched_queue
                                .enqueue(JobEnvelope::new(spec.job.clone(), spec.payload.clone()))
                                .await;
                        }
                    }
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(15)) => {}
                _ = sched_cancel_loop.cancelled() => break,
            }
        }
    });

    let job_admin = Arc::new(JobAdminState::new(job_queue, registry, schedule_store));
    let file_store = Arc::new(PgFileStore::new(db.clone()));
    file_store.ensure_schema().await.expect("files schema");
    let storage = Arc::new(StorageState::new(StorageConfig::from_env(), file_store));
    // Allow base64 uploads up to the configured limit (plus JSON/base64 overhead).
    let max_body = storage.config().max_bytes.saturating_mul(2) + 256 * 1024;

    // Sample orders resource is real Postgres-backed CRUD (Scope->SQL, LIKE->SQL).
    let orders_db: Arc<dyn Executor> = Arc::new(db.clone());
    orders_db
        .execute(Statement::new(
            "CREATE TABLE IF NOT EXISTS orders (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                qty INT NOT NULL DEFAULT 0,
                owner_id TEXT,
                site TEXT
            )",
            vec![],
        ))
        .await
        .expect("orders schema");
    orders_db
        .execute(Statement::new(
            "INSERT INTO orders (id, title, qty, owner_id, site)
             VALUES ('o1', 'Sample order', 1, 'admin', 'hq')
             ON CONFLICT (id) DO NOTHING",
            vec![],
        ))
        .await
        .expect("orders seed");
    let orders_provider: Arc<dyn ResourceDataProvider> = Arc::new(
        TableResourceProvider::new(
            orders_db,
            "orders",
            "id",
            ["id", "title", "qty", "owner_id", "site"],
        )
        .with_column_types([("qty", ColumnType::Int)]),
    );
    let orders = OrdersPlugin::new(orders_provider);
    let mut module_app = ModuleAppBuilder::new()
        .module(SystemPlugin)
        .module(TaskPlugin)
        .module(StoragePlugin)
        .module(orders)
        .build()
        .expect("assemble plugins");
    module_app.start().await.expect("start plugins");

    let mut bag = take_admin_bag(module_app.contributions_mut()).expect("AdminPluginBag");
    apply_menu_seeds(catalog.as_ref(), &bag.menu_seeds)
        .await
        .expect("seed menus");
    for seed in &bag.menu_seeds {
        let _ = catalog
            .backfill_menu_i18n(seed.id.clone(), seed.title_i18n.clone())
            .await;
    }
    seed_admin(users.as_ref(), catalog.as_ref(), hasher.as_ref())
        .await
        .expect("seed admin");

    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    pg_audit.ensure_schema().await.expect("audit schema");
    let audit: Arc<dyn AuditSink> = pg_audit;
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new()).with_audit(audit);
    for contrib in bag.resources.drain(..) {
        admin_rt.register(contrib.definition, contrib.provider);
    }
    let admin: AppAdmin = Arc::new(admin_rt);

    let permission_codes = Arc::new(bag.permission_codes.clone());
    let users_dyn: SharedUsers = users.clone();
    let sessions_dyn: SharedSessions = sessions.clone();
    let hasher_bind: SharedHasher = hasher.clone();

    // Behind a reverse proxy every request shares the proxy's socket address, so
    // the login limiter would collapse to one bucket. Opt in to forwarded headers
    // only when a trusted proxy overwrites them (FORGE_TRUST_FORWARDED=1).
    let trust_forwarded = std::env::var("FORGE_TRUST_FORWARDED").as_deref() == Ok("1");
    let login_limit =
        RateLimitMiddleware::new(120, Duration::from_secs(60)).trust_forwarded(trust_forwarded);

    // nest (not merge): RateLimit must stay on login routes only.
    // forge-web Router::merge also extends middleware onto the parent.
    let login_routes = Router::new()
        .layer(Arc::new(login_limit))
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
        .get("/ready", HandlerFn::new(ready))
        .nest("", login_routes)
        .nest("", protected);

    let list_envelope = serde_json::json!({
        "type": "object",
        "required": ["data", "total"],
        "properties": {
            "data": { "type": "array", "items": {} },
            "total": { "type": "integer" }
        }
    });
    let openapi_value = OpenApiBuilder::new(
        OpenApiInfo::new("forge-admin", "0.1.0")
            .description("Forge Admin product host (plugin-assembled)"),
    )
    .with_bearer_auth()
    .with_error_envelope()
    .with_schema(
        "LoginRequest",
        serde_json::json!({
            "type": "object",
            "required": ["username", "password"],
            "properties": {
                "username": { "type": "string" },
                "password": { "type": "string" },
                "entry": { "type": "string" }
            }
        }),
    )
    .with_schema(
        "LoginResponse",
        serde_json::json!({
            "type": "object",
            "properties": {
                "token": { "type": "string" },
                "expires_at": { "type": "integer", "nullable": true }
            }
        }),
    )
    .with_schema("ListEnvelope", list_envelope)
    .with_schema(
        "RecordEnvelope",
        serde_json::json!({
            "type": "object",
            "required": ["data"],
            "properties": { "data": { "type": "object" } }
        }),
    )
    .with_schema(
        "MenuTree",
        serde_json::json!({
            "type": "object",
            "required": ["data"],
            "properties": { "data": { "type": "array", "items": {} } }
        }),
    )
    .with_schema(
        "FileUploadRequest",
        serde_json::json!({
            "type": "object",
            "required": ["filename", "content_base64"],
            "properties": {
                "filename": { "type": "string" },
                "content_base64": { "type": "string" }
            }
        }),
    )
    .operation(
        Method::GET,
        "/health",
        OperationDoc::new().summary("Liveness").tag("ops"),
    )
    .operation(
        Method::GET,
        "/ready",
        OperationDoc::new()
            .summary("Readiness (DB ping)")
            .tag("ops"),
    )
    .operation(
        Method::POST,
        "/auth/login",
        OperationDoc::new()
            .summary("Login")
            .tag("auth")
            .json_request("LoginRequest")
            .json_response("200", "LoginResponse"),
    )
    .operation(
        Method::POST,
        "/auth/locale",
        OperationDoc::new()
            .summary("Set UI locale")
            .tag("auth")
            .bearer_auth(),
    )
    .operation(
        Method::GET,
        "/admin/menus/tree",
        OperationDoc::new()
            .summary("Visible menu tree")
            .tag("system")
            .bearer_auth()
            .json_response("200", "MenuTree"),
    )
    .operation(
        Method::GET,
        "/admin/users",
        OperationDoc::new()
            .summary("List users")
            .tag("system")
            .bearer_auth()
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
    )
    .operation(
        Method::GET,
        "/admin/login-logs",
        OperationDoc::new()
            .summary("Login logs")
            .tag("system")
            .bearer_auth()
            .refine_list_query()
            .json_response("200", "ListEnvelope"),
    )
    .operation(
        Method::GET,
        "/admin/files",
        OperationDoc::new()
            .summary("List files")
            .tag("ops")
            .bearer_auth()
            .json_response("200", "ListEnvelope"),
    )
    .operation(
        Method::POST,
        "/admin/files",
        OperationDoc::new()
            .summary("Upload file (base64)")
            .tag("ops")
            .bearer_auth()
            .json_request("FileUploadRequest")
            .json_response("200", "RecordEnvelope"),
    )
    .operation(
        Method::GET,
        "/admin/job-schedules",
        OperationDoc::new()
            .summary("List job schedules")
            .tag("ops")
            .bearer_auth()
            .json_response("200", "ListEnvelope"),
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
    let db_for_ready = db.clone();
    b.singleton::<DbPing>(move || Ok(DbPing(db_for_ready.clone())))
        .unwrap();
    let container = b.build().unwrap();

    let state = ForgeAxumState::new(container, router).max_body_bytes(max_body);
    let listen = HttpListenConfig::from_env_or("127.0.0.1", 3020)
        .unwrap_or_else(|_| HttpListenConfig::new("127.0.0.1", 3020));
    let addr = listen.socket_addr().expect("listen addr");
    println!("Forge Admin on http://{addr}");
    println!("OpenAPI: http://{addr}/openapi.json");
    println!("login: POST /auth/login (username=admin; password from FORGE_ADMIN_PASSWORD)");
    let shutdown = async move {
        shutdown_signal().await;
        tracing::info!("shutdown signal received");
        worker_cancel.cancel();
        sched_cancel.cancel();
        match module_app
            .shutdown_with_timeout(Duration::from_secs(10))
            .await
        {
            Ok(report) => tracing::info!(
                released = report.released_resources,
                failed = ?report.failed_resources,
                "shutdown complete"
            ),
            Err(e) => tracing::error!(error = %e, "shutdown failed"),
        }
    };
    serve_with_shutdown(addr, state, shutdown)
        .await
        .expect("serve");
}
