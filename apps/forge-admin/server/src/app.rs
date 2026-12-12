//! Host process entry — assembles Modules and serves until shutdown.

use crate::config::AppConfig;
use crate::host::{self, HostBuildInput};
use crate::minimal;
use crate::obs::{install_observability, shutdown_signal};
use crate::runtime;
use forge_compose::HostKind;
use forge_compose::ResolvedProfile;
use forge_data_postgres::PgDatabase;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_web_axum::prepare_router;

/// Assemble the product host and run until shutdown.
///
/// Config loading and process exit stay in `main`; this owns connect,
/// delegates migrate + service construction to [`host::build`], then binds and serves.
pub async fn run(config: AppConfig, resolved: ResolvedProfile) -> Result<(), String> {
    match resolved.kind {
        HostKind::Admin => run_admin(config, resolved).await,
        HostKind::Minimal => minimal::run(config, resolved).await,
    }
}

async fn run_admin(config: AppConfig, resolved: ResolvedProfile) -> Result<(), String> {
    let role_plan = RuntimeRolePlan::for_role(config.process_role);
    install_observability(&config);
    tracing::info!(role = %config.process_role, ?role_plan, "process role plan");

    let database_url = config
        .database_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "FORGE_DATABASE_URL is required for Admin profiles".to_string())?;
    let db = PgDatabase::connect(database_url)
        .await
        .map_err(|e| format!("connect Postgres failed: {e}"))?;

    let max_body = config.max_body_bytes();
    let addr = config.listen.socket_addr().map_err(|error| {
        format!(
            "invalid listen address {}:{}: {error}",
            config.listen.host, config.listen.port
        )
    })?;
    let expose_docs = config.expose_docs;
    let process_role = config.process_role;

    let built = host::build(HostBuildInput {
        config,
        database: db,
        profile: resolved,
    })
    .await?;

    let router = prepare_router(built.router, max_body);
    if role_plan.http {
        println!("Forge Admin on http://{addr} (role={})", process_role);
        if expose_docs {
            println!("OpenAPI: http://{addr}/openapi.json");
        }
        println!("login: POST /auth/login (username=admin; password from FORGE_ADMIN_PASSWORD)");
    } else {
        println!(
            "Forge Admin role={} (HTTP disabled; workers={} scheduler={})",
            process_role, role_plan.workers, role_plan.scheduler
        );
    }
    runtime::serve_http_or_idle(
        &role_plan,
        addr,
        router,
        built.module_app,
        built.runtime_roles,
        shutdown_signal(),
    )
    .await;
    Ok(())
}
