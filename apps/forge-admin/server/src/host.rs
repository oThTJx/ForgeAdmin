//! Testable host assembly — builds AdminRuntime / router / container without binding TCP.

use crate::config::{AppConfig, CacheDriver};
use crate::http_handlers::{DbPing, MetricsDoc, OpenApiDoc};
use crate::openapi_catalog;
use crate::runtime;
use crate::database::seeders::{product_seed_registry, ProductSeedInput};
use forge_seed::{context, SeedRunner, DEFAULT_SEED_LOCK_KEY, PgSeedStore};
use forge_admin_runtime::{
    AdminRuntime, AdminUnitOfWork, AuditSink, MenuSeed, PermissionPolicy, PgAuditLog, SharedAudit,
};
use forge_cache::{Cache, MemoryCacheStore};
use forge_cache_redis::RedisCacheStore;
use forge_contracts::cache::CacheStore;
use forge_events::{
    EventDispatcher, EventHandler, EventEnvelope, OutboxAppenderAdapter, OutboxRelay, PgOutboxStore,
};
use forge_admin_storage::{PgFileStore, SharedStorage, StorageModule, StorageState};
use forge_admin_system::{
    public_routes, CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog, PgIdempotencyStore,
    PgNotificationStore, PgSavedViewStore, RedisCaptchaStore, SharedCaptchas, SharedCatalog,
    SharedHasher, SharedInvalidation, SharedNotifications, SharedSavedViews, SharedSessions,
    SharedUsers, SystemModule,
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
use forge_kernel::di::{Container, ContainerBuilder};
use forge_kernel::module::{ModuleApp, ModuleAppBuilder};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, Method, OpenApiBuilder, OpenApiInfo,
    OriginPolicy, RateLimitMiddleware, RequestIdMiddleware, Router, SecurityHeadersMiddleware,
    TimeoutMiddleware, TracingAccessLog, UrlGenerator,
};
use std::sync::Arc;
use std::time::Duration;

type AppAdmin = Arc<AdminRuntime<PermissionPolicy>>;

/// Inputs for assembling the product host without serving HTTP.
pub struct HostBuildInput {
    pub config: AppConfig,
    pub database: PgDatabase,
}

/// Assembled host services ready for tests or `app::run` bind/serve.
pub struct BuiltHost {
    pub container: Container,
    pub router: Router,
    pub admin: Arc<AdminRuntime<PermissionPolicy>>,
    pub runtime_roles: crate::runtime::RoleRuntime,
    /// Owned module lifecycle for graceful shutdown in `app::run`.
    pub(crate) module_app: ModuleApp,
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

/// Build services, router, and DI container without binding a TCP listener.
pub async fn build(input: HostBuildInput) -> Result<BuiltHost, String> {
    let HostBuildInput { config, database: db } = input;
    let role_plan = RuntimeRolePlan::for_role(config.process_role);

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

    let outbox_store = Arc::new(PgOutboxStore::new(&db));
    struct TracingEventHandler;
    impl EventHandler for TracingEventHandler {
        fn handle<'a>(
            &'a self,
            event: &'a EventEnvelope,
        ) -> forge_events::EventFuture<'a, ()> {
            Box::pin(async move {
                tracing::info!(
                    event_id = %event.id,
                    topic = %event.name,
                    "outbox event delivered"
                );
                Ok(())
            })
        }
    }
    let tracing_handler: Arc<dyn EventHandler> = Arc::new(TracingEventHandler);
    let mut dispatcher = EventDispatcher::new();
    for topic in ["orders.created", "orders.updated", "orders.deleted"] {
        dispatcher.subscribe(topic, tracing_handler.clone());
    }
    let relay = OutboxRelay::new((*outbox_store).clone(), dispatcher);
    runtime::start_outbox_relay(
        &role_plan,
        relay,
        config.event_relay_batch,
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
    let objects = crate::config::build_object_store(&config).await?;
    let storage = Arc::new(StorageState::new(
        config.storage.clone(),
        file_store,
        objects,
    ));

    let (mut menus, mut permission_codes, mut protected_routes) = collect_capability_seeds();

    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    let uow: Arc<dyn AdminUnitOfWork> = Arc::new(db.clone());
    let outbox_appender = Arc::new(OutboxAppenderAdapter::new(outbox_store));
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"))
        .with_audit(audit.clone())
        .with_transaction_factory(uow)
        .with_outbox(outbox_appender)
        .map_err(|e| e.to_string())?;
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
            OrdersExtension, ORDERS_COLUMNS, RESOURCE_ID as ORDERS_RESOURCE,
        };
        use forge_admin_runtime::{ColumnType, TableResourceProvider};
        use forge_data::Executor;

        let orders_db: Arc<dyn Executor> = Arc::new(db.clone());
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
        use forge_admin_crm::{providers_from_db, CrmExtension};
        use forge_data::Executor;

        let crm_db: Arc<dyn Executor> = Arc::new(db.clone());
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

    if config.run_seeds {
        let seed_store = PgSeedStore::new(db.clone());
        seed_store
            .ensure_schema()
            .await
            .expect("seed ledger schema");
        let registry = product_seed_registry(ProductSeedInput {
            admin_password: config.admin_password.clone(),
            catalog: catalog.clone(),
            users: users.clone(),
            hasher: hasher.clone(),
            notifications: notifications.clone(),
            menus: menus.clone(),
            db: Arc::new(db.clone()),
        })
        .expect("product seed registry");
        let force = config.seed_force;
        let runner_ctx = context(forge_kernel::di::ContainerBuilder::new().build().unwrap());
        let ledger = Arc::new(seed_store.clone());
        seed_store
            .run_locked(DEFAULT_SEED_LOCK_KEY, async move |_db| {
                SeedRunner::new(registry, ledger, runner_ctx)
                    .run_pending(force)
                    .await
            })
            .await
            .expect("run product seeds");
    }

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
        .named(
            "host.realtime.ws",
            Method::GET,
            "/realtime/ws",
            HandlerFn::new(crate::http_handlers::realtime_ws),
        )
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
        .named(
            "host.health",
            Method::GET,
            "/health",
            HandlerFn::new(crate::http_handlers::health),
        )
        .named(
            "host.ready",
            Method::GET,
            "/ready",
            HandlerFn::new(crate::http_handlers::ready),
        )
        .named(
            "host.metrics",
            Method::GET,
            "/metrics",
            HandlerFn::new(crate::http_handlers::metrics),
        );
    if config.expose_docs {
        api = api.get("/docs", HandlerFn::new(crate::http_handlers::docs));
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
        api.get("/openapi.json", HandlerFn::new(crate::http_handlers::openapi))
            .with_metrics(http_metrics.clone())
    } else {
        api.with_metrics(http_metrics.clone())
    };

    let mut urls = UrlGenerator::try_from_router(&router)
        .map_err(|e| format!("named route URL map: {e}"))?;
    if let Some(base) = config.public_url.as_deref() {
        urls = urls
            .with_base(base)
            .map_err(|e| format!("FORGE_PUBLIC_URL: {e}"))?;
    }
    let urls = Arc::new(urls);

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
    let admin_for_di = admin.clone();
    b.singleton::<AppAdmin>(move || Ok(admin_for_di.clone()))
        .unwrap();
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
    let urls_for_di = urls.clone();
    b.singleton::<Arc<UrlGenerator>>(move || Ok(urls_for_di.clone()))
        .unwrap();

    let ws_origins = Arc::new(config.ws_origins.clone());
    b.singleton::<Arc<OriginPolicy>>(move || Ok(ws_origins.clone()))
        .unwrap();

    // Optional application cache — never authority for auth/session/permissions.
    // Redis adapter uses a fixed infrastructure prefix; `Cache` owns FORGE_CACHE_NAMESPACE.
    let optional_cache: Option<Arc<Cache>> = match config.cache_driver {
        CacheDriver::None => None,
        CacheDriver::Memory => {
            let store: Arc<dyn CacheStore> = Arc::new(MemoryCacheStore::new());
            Some(Arc::new(
                Cache::new(config.cache_namespace.clone(), store)
                    .map_err(|e| format!("cache namespace: {e}"))?,
            ))
        }
        CacheDriver::Redis => {
            let url = config
                .redis_url
                .as_deref()
                .ok_or_else(|| "FORGE_CACHE_DRIVER=redis requires FORGE_REDIS_URL".to_string())?;
            let store = RedisCacheStore::connect(url, "forge-cache")
                .await
                .map_err(|e| format!("cache redis: {e}"))?;
            let store: Arc<dyn CacheStore> = Arc::new(store);
            Some(Arc::new(
                Cache::new(config.cache_namespace.clone(), store)
                    .map_err(|e| format!("cache namespace: {e}"))?,
            ))
        }
    };
    if let Some(cache) = optional_cache {
        b.singleton::<Arc<Cache>>(move || Ok(cache.clone()))
            .unwrap();
    }

    let container = b.build().unwrap();

    Ok(BuiltHost {
        container,
        router,
        admin,
        runtime_roles: role_runtime,
        module_app,
    })
}
