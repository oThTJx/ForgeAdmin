//! Testable host assembly — builds AdminRuntime / router / container without binding TCP.

use crate::config::{AppConfig, CacheDriver};
use crate::database::seeders::{product_seed_registry, ProductSeedInput};
use crate::http::{DbPing, MetricsDoc, OpenApiDoc};
use crate::jobs::EchoJob;
use crate::openapi_catalog;
use crate::runtime;
use forge_admin_runtime::{
    AdminResourceContribution, AdminRuntime, AdminUnitOfWork, AuditSink, MenuContribution,
    PermissionContribution, PermissionPolicy, PgAuditLog, SharedAudit,
};
use forge_admin_storage::{PgFileStore, SharedStorage, StorageModule, StorageState};
use forge_admin_system::{
    CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog, PgIdempotencyStore,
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
use forge_cache::{Cache, MemoryCacheStore};
use forge_cache_redis::RedisCacheStore;
use forge_compose::{dump_profile, load_profile_file, preflight_seams, resolve_profile};
use forge_contracts::cache::CacheStore;
use forge_data_postgres::PgDatabase;
use forge_events::{EventDispatcher, OutboxAppenderAdapter, OutboxRelay, PgOutboxStore};
use forge_jobs::{JobDefinition, JobQueue, JobRegistry, PgJobQueue, ScheduleSpec};
use forge_kernel::di::{Container, ContainerBuilder};
use forge_kernel::module::{ModuleApp, ModuleAppBuilder};
use forge_kernel::runtime::RuntimeRolePlan;
use forge_seed::{context, PgSeedStore, SeedRunner, DEFAULT_SEED_LOCK_KEY};
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, Method, OpenApiBuilder, OpenApiInfo,
    OriginPolicy, PublicRouterContribution, RateLimitMiddleware, RequestIdMiddleware, Router,
    RouterContribution, SecurityHeadersMiddleware, TimeoutMiddleware, TracingAccessLog,
    UrlGenerator,
};
use std::path::PathBuf;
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

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("..")
}

/// Build services, router, and DI container without binding a TCP listener.
pub async fn build(input: HostBuildInput) -> Result<BuiltHost, String> {
    let HostBuildInput {
        config,
        database: db,
    } = input;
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
    let mut dispatcher = EventDispatcher::new();
    crate::listeners::register_default(&mut dispatcher);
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

    let root = repo_root();
    let profile_path = root.join("apps/forge-admin/profile.toml");
    let bundles_dir = root.join("bundles");
    let profile = load_profile_file(&profile_path)
        .map_err(|e| format!("load profile {}: {e}", profile_path.display()))?;
    let resolved = resolve_profile(&profile, &bundles_dir)
        .map_err(|e| format!("resolve profile: {e}"))?;
    tracing::info!("{}", dump_profile(&resolved).trim_end());
    preflight_seams(&resolved, crate::catalog::describe)
        .map_err(|e| format!("profile preflight: {e}"))?;

    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    let uow: Arc<dyn AdminUnitOfWork> = Arc::new(db.clone());
    let outbox_appender = Arc::new(OutboxAppenderAdapter::new(outbox_store));
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"))
        .with_audit(audit.clone())
        .with_transaction_factory(uow)
        .with_outbox(outbox_appender)
        .map_err(|e| e.to_string())?;

    let mut module_builder = ModuleAppBuilder::new();
    if crate::catalog::enabled(&resolved, forge_admin_system::MODULE_ID) {
        module_builder = module_builder.module(SystemModule);
    }
    if crate::catalog::enabled(&resolved, forge_admin_task::MODULE_ID) {
        module_builder = module_builder.module(TaskModule);
    }
    if crate::catalog::enabled(&resolved, forge_admin_storage::MODULE_ID) {
        module_builder = module_builder.module(StorageModule);
    }

    #[cfg(feature = "orders")]
    if crate::catalog::enabled(&resolved, forge_admin_orders::MODULE_ID) {
        use forge_admin_orders::ORDERS_COLUMNS;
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
        module_builder =
            module_builder.module(forge_admin_orders::OrdersModule::new(orders_provider));
    }

    #[cfg(feature = "crm")]
    if crate::catalog::enabled(&resolved, forge_admin_crm::MODULE_ID) {
        use forge_admin_crm::providers_from_db;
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
        module_builder = module_builder.module(forge_admin_crm::CrmModule::new(providers));
    }

    let mut module_app = module_builder.build().expect("assemble modules (register)");
    module_app.start().await.expect("start modules");

    let menus = module_app
        .contributions_mut()
        .take::<MenuContribution>()
        .unwrap_or_default()
        .seeds;
    let permission_codes = module_app
        .contributions_mut()
        .take::<PermissionContribution>()
        .unwrap_or_default()
        .codes;
    let protected_routes = module_app
        .contributions_mut()
        .take::<RouterContribution>()
        .unwrap_or_default()
        .router;
    let public_routes = module_app
        .contributions_mut()
        .take::<PublicRouterContribution>()
        .unwrap_or_default()
        .router;
    let resource_bag = module_app
        .contributions_mut()
        .take::<AdminResourceContribution>()
        .unwrap_or_default();
    // Provider-backed resources (orders/crm) are already registered above.
    // Remaining Module contributions are audit/OpenAPI metadata only.
    for def in resource_bag.resources {
        if admin_rt.resource(def.id.as_str()).is_err() {
            admin_rt
                .register_audit_resource(def)
                .expect("register module audit resource");
        }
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
        .merge(public_routes);

    let protected = Router::new()
        .layer(Arc::new(AuthSessionMiddleware::required()))
        .layer(Arc::new(forge_web::IdempotencyMiddleware::new(Arc::new(
            PgIdempotencyStore::new(db.clone()),
        ))))
        .named(
            "host.realtime.ws",
            Method::GET,
            "/realtime/ws",
            HandlerFn::new(crate::http::realtime_ws),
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
            HandlerFn::new(crate::http::health),
        )
        .named(
            "host.ready",
            Method::GET,
            "/ready",
            HandlerFn::new(crate::http::ready),
        )
        .named(
            "host.metrics",
            Method::GET,
            "/metrics",
            HandlerFn::new(crate::http::metrics),
        );
    if config.expose_docs {
        api = api.get("/docs", HandlerFn::new(crate::http::docs));
    }
    let api = api.nest("", login_routes).nest("", protected);

    #[cfg_attr(not(any(feature = "orders", feature = "crm")), allow(unused_mut))]
    let mut openapi_docs = openapi_catalog::with_product_schemas(
        OpenApiBuilder::new(
            OpenApiInfo::new("forge-admin", "0.1.0")
                .description("Forge Admin product host (Module / Bundle / Profile)"),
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
        api.get("/openapi.json", HandlerFn::new(crate::http::openapi))
            .with_metrics(http_metrics.clone())
    } else {
        api.with_metrics(http_metrics.clone())
    };

    let mut urls =
        UrlGenerator::try_from_router(&router).map_err(|e| format!("named route URL map: {e}"))?;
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
