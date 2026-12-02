//! Host process entry — assembles modules/extensions and serves until shutdown.

use crate::config::AppConfig;
use crate::http_handlers::{
    docs, health, metrics as metrics_handler, openapi, ready, DbPing, MetricsDoc, OpenApiDoc,
};
use crate::obs::{install_observability, shutdown_signal};
use crate::openapi_catalog;
use crate::runtime;
use crate::migrations;
use crate::seed::seed_admin;
use forge_admin_runtime::{
    AdminRuntime, AuditSink, MenuSeed, PermissionPolicy, PgAuditLog, SharedAudit,
};
use forge_admin_storage::{PgFileStore, SharedStorage, StorageModule, StorageState};
use forge_admin_system::{
    apply_menu_seeds, public_routes, CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog,
    PgIdempotencyStore, PgNotificationStore, PgSavedViewStore, RedisCaptchaStore, SharedCaptchas,
    SharedCatalog, SharedHasher, SharedInvalidation, SharedNotifications, SharedSavedViews,
    SharedSessions, SharedUsers, SystemModule,
};
use forge_admin_task::{JobAdminState, PgScheduleStore, ScheduleStore, SharedJobAdmin, TaskModule};
use forge_auth::{
    default_hasher, shared_auth, AuthGateway, AuthService, AuthSessionMiddleware,
    LoginAttemptStore, PasswordHasher, PgLoginAttemptStore, PgSessionStore, PgUserDirectory,
    RedisLoginAttemptStore, RedisSessionStore, SessionStore, SharedAuth,
};
#[cfg(any(feature = "orders", feature = "crm"))]
use forge_contracts::PLATFORM_API_VERSION;
use forge_data_postgres::PgDatabase;
#[cfg(any(feature = "orders", feature = "crm"))]
use forge_extension_host::ExtensionHost;
use forge_jobs::{
    JobDefinition, JobFuture, JobHandler, JobInvokeContext, JobQueue, JobRegistry, PgJobQueue,
    ScheduleSpec,
};
use forge_kernel::di::ContainerBuilder;
use forge_kernel::module::ModuleAppBuilder;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, OpenApiBuilder, OpenApiInfo,
    RateLimitMiddleware, RequestIdMiddleware, Router, SecurityHeadersMiddleware, TimeoutMiddleware,
    TracingAccessLog,
};
use forge_web_axum::ForgeAxumState;
use std::sync::Arc;
use std::time::Duration;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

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

/// Assemble auth over either Postgres or Redis session/lockout stores. Both
/// concrete services are boxed behind the same DI traits.
fn build_auth<S>(
    users: Arc<PgUserDirectory>,
    sessions: Arc<S>,
    hasher: Arc<dyn PasswordHasher>,
    ttl: Duration,
    attempts: Arc<dyn LoginAttemptStore>,
) -> (SharedAuth, SharedInvalidation, SharedSessions)
where
    S: SessionStore + Clone + 'static,
{
    let svc = AuthService::new(users, sessions.clone())
        .with_hasher(hasher)
        .with_login_attempts(attempts)
        .with_session_ttl(ttl);
    let invalidation: SharedInvalidation = Arc::new(svc.clone());
    let sessions: SharedSessions = sessions;
    (shared_auth(svc), invalidation, sessions)
}

fn collect_capability_seeds() -> (Vec<MenuSeed>, Vec<String>, Router) {
    let mut menus = Vec::new();
    menus.extend(forge_admin_system::menu_seeds());
    menus.extend(forge_admin_task::menu_seeds());
    menus.extend(forge_admin_storage::menu_seeds());

    let mut permissions: Vec<String> = forge_admin_system::permission_codes()
        .into_iter()
        .map(str::to_string)
        .collect();
    permissions.extend(
        forge_admin_task::permission_codes()
            .into_iter()
            .map(str::to_string),
    );
    permissions.extend(
        forge_admin_storage::permission_codes()
            .into_iter()
            .map(str::to_string),
    );

    let routes = forge_admin_system::protected_routes()
        .merge(forge_admin_task::routes())
        .merge(forge_admin_storage::routes());

    (menus, permissions, routes)
}

/// Assemble the product host and run until shutdown.
///
/// Config loading and process exit stay in `main`; this owns module construction
/// and startup order.
pub async fn run(config: AppConfig) -> Result<(), String> {
    let role_plan = RuntimeRolePlan::for_role(config.process_role);
    install_observability(&config);
    tracing::info!(role = %config.process_role, ?role_plan, "process role plan");

    let db = PgDatabase::connect(&config.database_url)
        .await
        .map_err(|e| format!("connect Postgres failed: {e}"))?;

    migrations::run(&db).await.expect("migrations");

    let users = Arc::new(PgUserDirectory::new(db.clone()));

    let catalog_backend = PgCatalog::new(db.clone());
    let catalog: SharedCatalog = Arc::new(catalog_backend);

    let hasher = default_hasher();
    // Redis is optional shared state; Postgres remains the source of truth.
    let (auth, invalidation, sessions) = match config.redis_url.as_deref() {
        Some(url) => {
            let sessions = Arc::new(
                RedisSessionStore::connect(url, "forge")
                    .await
                    .expect("redis session store"),
            );
            let attempts = Arc::new(
                RedisLoginAttemptStore::connect(url, "forge")
                    .await
                    .expect("redis lockout store"),
            );
            build_auth(
                users.clone(),
                sessions,
                hasher.clone(),
                config.session_ttl,
                attempts,
            )
        }
        None => {
            let sessions = Arc::new(PgSessionStore::new(db.clone()));
            let attempts = Arc::new(PgLoginAttemptStore::new(db.clone()));
            build_auth(
                users.clone(),
                sessions,
                hasher.clone(),
                config.session_ttl,
                attempts,
            )
        }
    };

    let pg_queue = Arc::new(PgJobQueue::new(db.clone()));
    let job_queue: Arc<dyn JobQueue> = pg_queue;

    let mut registry = JobRegistry::new();
    registry.register(
        JobDefinition::new("demo.echo").permission("task.run"),
        Arc::new(EchoJob),
    );
    let registry = Arc::new(registry);

    let schedule_store = Arc::new(PgScheduleStore::new(db.clone()));
    // Seed demo schedule only when this process owns the scheduler role.
    if role_plan.scheduler
        && schedule_store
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

    let mut role_runtime = runtime::RoleRuntime::default();
    runtime::start_worker(
        &role_plan,
        registry.clone(),
        job_queue.clone(),
        users.clone(),
        &mut role_runtime,
    );
    runtime::start_scheduler(
        &role_plan,
        schedule_store.clone(),
        job_queue.clone(),
        &mut role_runtime,
    );

    let job_admin = Arc::new(JobAdminState::new(job_queue, registry, schedule_store));
    let file_store = Arc::new(PgFileStore::new(db.clone()));
    let storage = Arc::new(StorageState::new(config.storage.clone(), file_store));
    let max_body = config.max_body_bytes();

    let (mut menus, mut permission_codes, mut protected_routes) = collect_capability_seeds();

    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"))
        .with_audit(audit.clone());
    for def in forge_admin_system::audit_resources() {
        admin_rt
            .register_audit_resource(def)
            .expect("register system audit resource");
    }
    for def in forge_admin_task::audit_resources() {
        admin_rt
            .register_audit_resource(def)
            .expect("register task audit resource");
    }
    for def in forge_admin_storage::audit_resources() {
        admin_rt
            .register_audit_resource(def)
            .expect("register storage audit resource");
    }

    // Core capability modules always; business extensions are feature-gated.
    #[cfg_attr(not(any(feature = "orders", feature = "crm")), allow(unused_mut))]
    let mut module_builder = ModuleAppBuilder::new()
        .module(SystemModule)
        .module(TaskModule)
        .module(StorageModule);

    #[cfg(any(feature = "orders", feature = "crm"))]
    let mut extension_host = ExtensionHost::new(PLATFORM_API_VERSION);

    #[cfg(feature = "orders")]
    {
        use forge_admin_orders::{
            seed_sample, OrdersExtension, ORDERS_COLUMNS, RESOURCE_ID as ORDERS_RESOURCE,
        };
        use forge_admin_runtime::{ColumnType, TableResourceProvider};
        use forge_data::Executor;

        let orders_db: Arc<dyn Executor> = Arc::new(db.clone());
        seed_sample(orders_db.as_ref())
            .await
            .expect("orders sample seed");
        let orders_provider = Arc::new(
            TableResourceProvider::new(orders_db, "orders", "id", ORDERS_COLUMNS.iter().copied())
                .with_column_types([
                    ("qty", ColumnType::Int),
                    ("deleted", ColumnType::Bool),
                    ("version", ColumnType::Int),
                ]),
        );
        admin_rt
            .register(
                forge_admin_orders::resource_definition(),
                orders_provider.clone(),
            )
            .expect("register orders resource");
        menus.extend(forge_admin_orders::menu_seeds());
        permission_codes.extend(
            forge_admin_orders::permission_codes()
                .into_iter()
                .map(str::to_string),
        );
        protected_routes = protected_routes.merge(forge_admin_orders::routes());
        let _ = ORDERS_RESOURCE;
        extension_host.register(OrdersExtension::new(orders_provider));
    }

    #[cfg(feature = "crm")]
    {
        use forge_admin_crm::{providers_from_db, seed_sample, CrmExtension};
        use forge_data::Executor;

        let crm_db: Arc<dyn Executor> = Arc::new(db.clone());
        seed_sample(crm_db.as_ref()).await.expect("crm sample seed");
        let providers = providers_from_db(crm_db);
        let defs = forge_admin_crm::resource_definitions();
        let pairs = [
            (defs[0].clone(), providers.customers.clone()),
            (defs[1].clone(), providers.contacts.clone()),
            (defs[2].clone(), providers.opportunities.clone()),
            (defs[3].clone(), providers.activities.clone()),
            (defs[4].clone(), providers.products.clone()),
        ];
        for (def, provider) in pairs {
            admin_rt
                .register(def, provider)
                .expect("register crm resource");
        }
        menus.extend(forge_admin_crm::menu_seeds());
        permission_codes.extend(forge_admin_crm::permission_codes());
        protected_routes = protected_routes.merge(forge_admin_crm::routes());
        extension_host.register(CrmExtension::new(providers));
    }

    #[cfg(any(feature = "orders", feature = "crm"))]
    {
        let catalog = extension_host.preflight().expect("extension preflight");
        for module in catalog.into_modules() {
            module_builder = module_builder.module_arc(module);
        }
    }

    let mut module_app = module_builder.build().expect("assemble modules (register)");
    module_app.start().await.expect("start modules");

    apply_menu_seeds(catalog.as_ref(), &menus)
        .await
        .expect("seed menus");
    for seed in &menus {
        let _ = catalog
            .backfill_menu_i18n(seed.id.clone(), seed.title_i18n.clone())
            .await;
    }

    let admin: AppAdmin = Arc::new(admin_rt);
    let permission_codes = Arc::new(permission_codes);
    let users_dyn: SharedUsers = users.clone();
    let sessions_dyn: SharedSessions = sessions;
    let hasher_bind: SharedHasher = hasher.clone();
    let captcha_store: Arc<dyn CaptchaStore> = match config.redis_url.as_deref() {
        Some(url) => Arc::new(
            RedisCaptchaStore::connect(url, "forge")
                .await
                .expect("redis captcha store"),
        ),
        None => Arc::new(PgCaptchaStore::new(db.clone())),
    };
    let captchas = Arc::new(CaptchaSettings::new(captcha_store, config.captcha_required));
    let notifications: SharedNotifications = Arc::new(PgNotificationStore::new(db.clone()));
    let saved_views: SharedSavedViews = Arc::new(PgSavedViewStore::new(db.clone()));

    seed_admin(
        users.as_ref(),
        catalog.as_ref(),
        hasher.as_ref(),
        &config.admin_password,
        Some(notifications.as_ref()),
    )
    .await
    .expect("seed admin");

    // Behind a reverse proxy every request shares the proxy's socket address, so
    // the login limiter would collapse to one bucket. Opt in to forwarded headers
    // only when a trusted proxy overwrites them (FORGE_TRUST_FORWARDED=1).
    let trust_forwarded = config.trust_forwarded;
    let login_limit =
        RateLimitMiddleware::new(120, Duration::from_secs(60)).trust_forwarded(trust_forwarded);

    // nest (not merge): RateLimit must stay on login routes only.
    // forge-web Router::merge also extends middleware onto the parent.
    let login_routes = Router::new()
        .layer(Arc::new(login_limit))
        .merge(public_routes());

    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .layer(Arc::new(forge_web::IdempotencyMiddleware::new(Arc::new(
            PgIdempotencyStore::new(db.clone()),
        ))))
        .merge(protected_routes);

    let http_metrics = Arc::new(forge_web::Metrics::new());

    let mut api = Router::new()
        .layer(Arc::new(AccessLogMiddleware::new(Arc::new(
            TracingAccessLog,
        ))))
        .layer(Arc::new(RequestIdMiddleware::new()))
        .layer(Arc::new(CorsMiddleware::new()))
        .layer(Arc::new(SecurityHeadersMiddleware::new()))
        .layer(Arc::new(TimeoutMiddleware::new(Duration::from_secs(30))))
        .get("/health", HandlerFn::new(health))
        .get("/ready", HandlerFn::new(ready))
        .get("/metrics", HandlerFn::new(metrics_handler));
    if config.expose_docs {
        api = api.get("/docs", HandlerFn::new(docs));
    }
    let api = api.nest("", login_routes).nest("", protected);

    #[cfg_attr(not(any(feature = "orders", feature = "crm")), allow(unused_mut))]
    let mut openapi_docs = openapi_catalog::with_product_schemas(
        OpenApiBuilder::new(
            OpenApiInfo::new("forge-admin", "0.1.0")
                .description("Forge Admin product host (capability modules + extensions)"),
        )
        .with_bearer_auth()
        .with_error_envelope(),
    );
    openapi_docs = openapi_catalog::document_host_ops(openapi_docs, config.expose_docs);
    openapi_docs = openapi_catalog::document_system_routes(openapi_docs);
    openapi_docs = openapi_catalog::document_task_routes(openapi_docs);
    openapi_docs = openapi_catalog::document_storage_routes(openapi_docs);
    // Business Refine CRUD (relations/actions included) is derived from AdminResourceSpec.
    {
        let mut business = Vec::new();
        #[cfg(feature = "orders")]
        business.push(forge_admin_orders::resource_definition());
        #[cfg(feature = "crm")]
        business.extend(forge_admin_crm::resource_definitions());
        openapi_docs = openapi_catalog::document_admin_specs_crud(openapi_docs, &business);
    }

    let openapi_value = openapi_docs
        .build_checked(&api)
        .expect("openapi verified against assembled routes");

    let router = if config.expose_docs {
        api.get("/openapi.json", HandlerFn::new(openapi))
            .with_metrics(http_metrics.clone())
    } else {
        api.with_metrics(http_metrics.clone())
    };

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
    b.singleton::<SharedCaptchas>(move || Ok(captchas.clone()))
        .unwrap();
    b.singleton::<SharedNotifications>(move || Ok(notifications.clone()))
        .unwrap();
    b.singleton::<SharedSavedViews>(move || Ok(saved_views.clone()))
        .unwrap();
    b.singleton::<SharedInvalidation>(move || Ok(invalidation.clone()))
        .unwrap();
    b.singleton::<SharedAudit>(move || Ok(audit.clone()))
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
    let metrics_for_di = http_metrics.clone();
    let metrics_token = config.metrics_token.clone();
    b.singleton::<MetricsDoc>(move || {
        Ok(MetricsDoc {
            metrics: metrics_for_di.clone(),
            token: metrics_token.clone(),
        })
    })
    .unwrap();
    let db_for_ready = db.clone();
    b.singleton::<DbPing>(move || Ok(DbPing(db_for_ready.clone())))
        .unwrap();
    let container = b.build().unwrap();

    let state = ForgeAxumState::new(container, router).max_body_bytes(max_body);
    let addr = config.listen.socket_addr().expect("listen addr");
    if role_plan.http {
        println!(
            "Forge Admin on http://{addr} (role={})",
            config.process_role
        );
        if config.expose_docs {
            println!("OpenAPI: http://{addr}/openapi.json");
        }
        println!("login: POST /auth/login (username=admin; password from FORGE_ADMIN_PASSWORD)");
    } else {
        println!(
            "Forge Admin role={} (HTTP disabled; workers={} scheduler={})",
            config.process_role, role_plan.workers, role_plan.scheduler
        );
    }
    runtime::serve_http_or_idle(
        &role_plan,
        addr,
        state,
        module_app,
        role_runtime,
        shutdown_signal(),
    )
    .await;
    Ok(())
}
