//! Forge Admin host   assembles compile-time plugins into one product API.

mod config;
mod http_handlers;
mod migrations;
mod obs;
mod openapi_catalog;
mod seed;

use forge_admin_runtime::{AdminRuntime, AuditSink, PermissionPolicy, PgAuditLog};
use forge_auth::{
    default_hasher, shared_auth, AuthGateway, AuthService, AuthSessionMiddleware,
    DirectoryJobActorValidator, LoginAttemptStore, PasswordHasher, PgLoginAttemptStore,
    PgSessionStore, PgUserDirectory, RedisLoginAttemptStore, RedisSessionStore, SessionStore,
    SharedAuth,
};
use forge_data_postgres::PgDatabase;
use forge_jobs::{
    JobDefinition, JobEnvelope, JobFuture, JobHandler, JobInvokeContext, JobPrincipal, JobQueue,
    JobRegistry, JobWorker, PgJobQueue, ScheduleSpec,
};
use forge_kernel::core::Cancellation;
use forge_kernel::di::ContainerBuilder;
use forge_plugin_api::{take_admin_bag, ModuleAppBuilder, SharedAudit};
use forge_plugin_storage::{PgFileStore, SharedStorage, StoragePlugin, StorageState};
use forge_plugin_system::{
    apply_menu_seeds, public_routes, CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog,
    PgIdempotencyStore, PgNotificationStore, RedisCaptchaStore, SharedCaptchas, SharedCatalog,
    SharedHasher, SharedInvalidation, SharedNotifications, SharedSessions, SharedUsers,
    SystemPlugin,
};
use forge_plugin_task::{
    JobAdminState, PgScheduleStore, ScheduleStore, SharedJobAdmin, TaskPlugin,
};
use forge_web::{
    AccessLogMiddleware, CorsMiddleware, HandlerFn, Method, OpenApiBuilder, OpenApiInfo,
    OperationDoc, RateLimitMiddleware, RequestIdMiddleware, Router, SecurityHeadersMiddleware,
    TimeoutMiddleware, TracingAccessLog,
};
use forge_web_axum::{serve_with_shutdown, ForgeAxumState};
use http_handlers::{
    docs, health, metrics as metrics_handler, openapi, ready, DbPing, MetricsDoc, OpenApiDoc,
};
use obs::{install_observability, shutdown_signal};
use seed::seed_admin;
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

#[tokio::main]
async fn main() {
    let config = config::AppConfig::from_env().unwrap_or_else(|e| {
        eprintln!("config error: {e}");
        std::process::exit(1);
    });
    install_observability(&config);

    let db = PgDatabase::connect(&config.database_url)
        .await
        .unwrap_or_else(|e| {
            eprintln!("connect Postgres failed: {e}");
            std::process::exit(1);
        });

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
    // an actor (system authority). Fire ledger claims prevent multi-instance dupes.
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
                            match sched_store.try_claim_fire(&spec.id, minute).await {
                                Ok(true) => {
                                    let _ = sched_queue
                                        .enqueue(JobEnvelope::new(
                                            spec.job.clone(),
                                            spec.payload.clone(),
                                        ))
                                        .await;
                                }
                                Ok(false) => {}
                                Err(e) => {
                                    tracing::warn!(
                                        schedule = %spec.id,
                                        error = %e,
                                        "cron fire claim failed"
                                    );
                                }
                            }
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
    let storage = Arc::new(StorageState::new(config.storage.clone(), file_store));
    let max_body = config.max_body_bytes();

    // Product builtins always; business plugins are feature-gated (`orders`, `crm`).
    #[cfg_attr(not(any(feature = "orders", feature = "crm")), allow(unused_mut))]
    let mut module_builder = ModuleAppBuilder::new()
        .plugin(SystemPlugin)
        .plugin(TaskPlugin)
        .plugin(StoragePlugin);

    #[cfg(feature = "orders")]
    {
        use forge_admin_runtime::{ColumnType, TableResourceProvider};
        use forge_data::Executor;
        use forge_plugin_orders::{seed_sample, OrdersPlugin, ORDERS_COLUMNS};

        // Schema is owned by frozen host migrations; plugin only seeds + registers.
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
        module_builder = module_builder.plugin(OrdersPlugin::new(orders_provider));
    }

    #[cfg(feature = "crm")]
    {
        use forge_data::Executor;
        use forge_plugin_crm::{providers_from_db, CrmPlugin};
        let crm_db: Arc<dyn Executor> = Arc::new(db.clone());
        module_builder = module_builder.plugin(CrmPlugin::new(providers_from_db(crm_db)));
    }

    let mut module_app = module_builder
        .build()
        .expect("assemble plugins (preflight + register)");

    // Plugin migrations run before `initialize`: a plugin may need its own
    // tables (pools, reads) as soon as it starts.
    let mut bag = take_admin_bag(module_app.contributions_mut()).expect("AdminPluginBag");
    migrations::run_plugin(&db, &bag)
        .await
        .expect("plugin migrations");
    module_app.start().await.expect("start plugins");

    #[cfg(feature = "crm")]
    {
        use forge_data::Executor;
        use forge_plugin_crm::seed_sample;
        let crm_db: Arc<dyn Executor> = Arc::new(db.clone());
        seed_sample(crm_db.as_ref()).await.expect("crm sample seed");
    }

    apply_menu_seeds(catalog.as_ref(), &bag.menu_seeds)
        .await
        .expect("seed menus");
    for seed in &bag.menu_seeds {
        let _ = catalog
            .backfill_menu_i18n(seed.id.clone(), seed.title_i18n.clone())
            .await;
    }
    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    let mut admin_rt = AdminRuntime::new(PermissionPolicy::new().scope_by_dept("dept_id"))
        .with_audit(audit.clone());
    for contrib in bag.resources.drain(..) {
        admin_rt
            .register(contrib.definition, contrib.provider)
            .expect("register admin resource");
    }
    for def in bag.audit_resources.drain(..) {
        admin_rt
            .register_audit_resource(def)
            .expect("register audit resource");
    }
    let admin: AppAdmin = Arc::new(admin_rt);

    let permission_codes = Arc::new(bag.permission_codes.clone());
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
        .merge(std::mem::take(&mut bag.routes));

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
                .description("Forge Admin product host (plugin-assembled)"),
        )
        .with_bearer_auth()
        .with_error_envelope(),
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
        Method::GET,
        "/docs",
        OperationDoc::new().summary("Swagger UI").tag("ops"),
    )
    .operation(
        Method::GET,
        "/metrics",
        OperationDoc::new().summary("Prometheus metrics").tag("ops"),
    )
    .operation(
        Method::GET,
        "/auth/login-config",
        OperationDoc::new()
            .summary("Login form requirements (captcha)")
            .tag("auth"),
    )
    .operation(
        Method::GET,
        "/auth/captcha",
        OperationDoc::new()
            .summary("Issue a captcha challenge (PNG base64, single use)")
            .tag("auth"),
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
        "/admin/system/monitor",
        OperationDoc::new()
            .summary("Host and process telemetry")
            .tag("system")
            .bearer_auth(),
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
        "/admin/audit",
        OperationDoc::new()
            .summary("Write audit log")
            .description("Filters: resource_id, action, actor_user_id, limit")
            .tag("system")
            .bearer_auth()
            .query_param("resource_id", "Filter by resource id")
            .query_param("action", "Filter by action")
            .query_param("actor_user_id", "Filter by actor")
            .query_param("limit", "Max rows (1-500)")
            .json_response("200", "AuditListEnvelope"),
    )
    .operation(
        Method::GET,
        "/admin/access",
        OperationDoc::new()
            .summary("Authorize resource action for current user")
            .tag("system")
            .bearer_auth()
            .query_param("resource", "Resource id")
            .query_param("action", "create|update|delete|list|…")
            .json_response("200", "AccessResponse"),
    )
    .operation(
        Method::POST,
        "/admin/jobs",
        OperationDoc::new()
            .summary("Enqueue a registered job")
            .tag("ops")
            .bearer_auth()
            .json_request("JobEnqueueRequest")
            .json_response("200", "RecordEnvelope"),
    )
    .operation(
        Method::POST,
        "/admin/jobs/dead/{id}/requeue",
        OperationDoc::new()
            .summary("Requeue a dead letter")
            .tag("ops")
            .bearer_auth()
            .json_response("200", "RecordEnvelope"),
    )
    .operation(
        Method::DELETE,
        "/admin/jobs/dead/{id}",
        OperationDoc::new()
            .summary("Discard a dead letter")
            .tag("ops")
            .bearer_auth()
            .json_response("200", "OkEnvelope"),
    )
    .operation(
        Method::POST,
        "/admin/job-schedules",
        OperationDoc::new()
            .summary("Create job schedule")
            .tag("ops")
            .bearer_auth()
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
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
    );

    #[cfg(feature = "orders")]
    {
        openapi_docs = openapi_catalog::document_resource_crud(
            openapi_docs,
            "orders",
            "orders",
            "RecordEnvelope",
        );
    }

    #[cfg(feature = "crm")]
    {
        openapi_docs = openapi_catalog::document_resource_crud(
            openapi_docs,
            "customers",
            "crm",
            "CrmCustomer",
        );
        openapi_docs =
            openapi_catalog::document_resource_crud(openapi_docs, "contacts", "crm", "CrmContact");
        openapi_docs = openapi_catalog::document_resource_crud(
            openapi_docs,
            "opportunities",
            "crm",
            "CrmOpportunity",
        );
        openapi_docs = openapi_catalog::document_resource_crud(
            openapi_docs,
            "activities",
            "crm",
            "CrmActivity",
        );
        openapi_docs =
            openapi_catalog::document_resource_crud(openapi_docs, "products", "crm", "CrmProduct");
    }

    let openapi_value = openapi_docs.build(&api);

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
    println!("Forge Admin on http://{addr}");
    if config.expose_docs {
        println!("OpenAPI: http://{addr}/openapi.json");
    }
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
