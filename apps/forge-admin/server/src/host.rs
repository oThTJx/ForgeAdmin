//! Testable host assembly — orchestrates wiring slices without binding TCP.

use crate::config::AppConfig;
use crate::wiring::{self, di::DiInputs};
use forge_admin_runtime::{AdminRuntime, AdminUnitOfWork, AuditSink, PermissionPolicy, PgAuditLog};
use forge_auth::{
    default_hasher, PgLoginAttemptStore, PgSessionStore, PgUserDirectory, RedisLoginAttemptStore,
    RedisSessionStore,
};
use forge_data_postgres::PgDatabase;
use forge_kernel::di::Container;
use forge_kernel::module::ModuleApp;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_module_system::{
    CaptchaSettings, CaptchaStore, PgCaptchaStore, PgCatalog, PgNotificationStore,
    PgSavedViewStore, RedisCaptchaStore, SharedCatalog, SharedHasher, SharedNotifications,
    SharedSavedViews, SharedSessions, SharedUsers,
};
use forge_web::Router;
use std::sync::Arc;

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

/// Build services, router, and the unified ModuleApp DI container.
pub async fn build(input: HostBuildInput) -> Result<BuiltHost, String> {
    let HostBuildInput {
        config,
        database: db,
    } = input;
    let role_plan = RuntimeRolePlan::for_role(config.process_role);

    let users = Arc::new(PgUserDirectory::new(db.clone()));
    let catalog: SharedCatalog = Arc::new(PgCatalog::new(db.clone()));
    let hasher = default_hasher();

    let (auth, invalidation, sessions) = match config.redis_url.as_deref() {
        Some(url) => {
            let sessions = Arc::new(
                RedisSessionStore::connect(url, "forge")
                    .await
                    .map_err(|e| format!("redis session store: {e}"))?,
            );
            let attempts = Arc::new(
                RedisLoginAttemptStore::connect(url, "forge")
                    .await
                    .map_err(|e| format!("redis lockout store: {e}"))?,
            );
            wiring::auth::build_auth(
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
            wiring::auth::build_auth(
                users.clone(),
                sessions,
                hasher.clone(),
                config.session_ttl,
                attempts,
            )
        }
    };

    let resolved =
        crate::profile::load_boot_profile(config.profile_path.clone(), config.bundles_dir.clone())?;
    // assemble = register Contributions → capability catalog preflight.
    let mut modules = wiring::modules::assemble(&db, &resolved).await?;
    tracing::info!(
        owners = ?modules.migration_owners,
        fragments = modules.migration_fragments.len(),
        capabilities = modules.capability_catalog.len(),
        "module migration contribution"
    );
    // Side effects only after capability preflight succeeded.
    crate::database::migrations::assert_removal_guard(&db, &modules.migration_owners).await?;
    crate::database::migrations::run_with_fragments(&db, modules.migration_fragments.clone())
        .await?;
    modules
        .registration
        .start()
        .await
        .map_err(|e| format!("start modules: {e}"))?;

    let users_dyn: SharedUsers = users.clone();
    let mut jobs = wiring::jobs::build(
        &db,
        &role_plan,
        modules.job_handlers,
        users_dyn.clone(),
        &config,
    )
    .await?;
    // Listener bind (outbox dispatcher) stays after migrate + module start.
    let outbox = wiring::outbox::build(
        &db,
        &role_plan,
        config.event_relay_batch,
        &mut jobs.role_runtime,
    );
    let storage = wiring::storage::build(&config, &db).await?;

    let pg_audit = Arc::new(PgAuditLog::new(db.clone()));
    let audit: Arc<dyn AuditSink> = pg_audit;
    let uow: Arc<dyn AdminUnitOfWork> = Arc::new(db.clone());
    let admin_rt = wiring::admin::build_runtime(
        audit.clone(),
        uow,
        outbox.appender.clone(),
        std::mem::take(&mut modules.resources),
        std::mem::take(&mut modules.providers),
    )?;
    let admin: AppAdmin = Arc::new(admin_rt);

    let sessions_dyn: SharedSessions = sessions;
    let hasher_bind: SharedHasher = hasher.clone();
    let captcha_store: Arc<dyn CaptchaStore> = match config.redis_url.as_deref() {
        Some(url) => Arc::new(
            RedisCaptchaStore::connect(url, "forge")
                .await
                .map_err(|e| format!("redis captcha: {e}"))?,
        ),
        None => Arc::new(PgCaptchaStore::new(db.clone())),
    };
    let captchas = Arc::new(CaptchaSettings::new(captcha_store, config.captcha_required));
    let notifications: SharedNotifications = Arc::new(PgNotificationStore::new(db.clone()));
    let saved_views: SharedSavedViews = Arc::new(PgSavedViewStore::new(db.clone()));
    let menus = modules.menus.clone();

    let http = wiring::http::assemble(
        &config,
        &db,
        modules.public_routes,
        modules.protected_routes,
    )?;

    let run_seeds = config.run_seeds;
    let seed_force = config.seed_force;
    let admin_password = config.admin_password.clone();

    wiring::di::bind_all(
        modules.registration.services_mut(),
        DiInputs {
            config,
            db: db.clone(),
            auth,
            invalidation,
            catalog: catalog.clone(),
            users: users_dyn.clone(),
            sessions: sessions_dyn,
            hasher: hasher_bind.clone(),
            captchas,
            notifications: notifications.clone(),
            saved_views,
            audit: audit.clone(),
            admin: admin.clone(),
            permission_codes: Arc::new(modules.permission_codes),
            job_admin: jobs.job_admin,
            storage,
            openapi_value: http.openapi_value,
            http_metrics: http.http_metrics,
            urls: http.urls,
            capability_catalog: modules.capability_catalog.clone(),
            #[cfg(feature = "agent-run")]
            run_kinds: modules.run_kinds,
        },
    )
    .await?;

    let module_app = modules
        .registration
        .finish()
        .map_err(|e| format!("seal module DI: {e}"))?;
    let container = module_app.container().clone();

    // Seed after DI seal so SeedContext shares the ModuleApp Container.
    if run_seeds {
        wiring::seeds::run(wiring::seeds::SeedRunInput {
            db: &db,
            admin_password,
            seed_force,
            catalog,
            users: users_dyn,
            hasher: hasher_bind,
            notifications,
            menus,
            container: container.clone(),
        })
        .await?;
    }

    Ok(BuiltHost {
        container,
        router: http.router,
        admin,
        runtime_roles: jobs.role_runtime,
        module_app,
    })
}
