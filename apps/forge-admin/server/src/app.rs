//! Host process entry — assembles modules/extensions and serves until shutdown.

use crate::config::AppConfig;
use crate::host::{self, HostBuildInput};
use crate::obs::{install_observability, shutdown_signal};
use crate::runtime;
use crate::database::migrations;
use forge_data_postgres::PgDatabase;
use forge_kernel::runtime::RuntimeRolePlan;
use forge_web_axum::ForgeAxumState;

/// Assemble the product host and run until shutdown.
///
/// Config loading and process exit stay in `main`; this owns connect/migrate,
/// delegates service construction to [`host::build`], then binds and serves.
pub async fn run(config: AppConfig) -> Result<(), String> {
    let role_plan = RuntimeRolePlan::for_role(config.process_role);
    install_observability(&config);
    tracing::info!(role = %config.process_role, ?role_plan, "process role plan");

    let db = PgDatabase::connect(&config.database_url)
        .await
        .map_err(|e| format!("connect Postgres failed: {e}"))?;

    migrations::run(&db).await.expect("migrations");

    let max_body = config.max_body_bytes();
    let addr = config.listen.socket_addr().expect("listen addr");
    let expose_docs = config.expose_docs;
    let process_role = config.process_role;

    let built = host::build(HostBuildInput {
        config,
        database: db,
    })
    .await?;

    let state = ForgeAxumState::new(built.container, built.router).max_body_bytes(max_body);
    if role_plan.http {
        println!(
            "Forge Admin on http://{addr} (role={})",
            process_role
        );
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
        state,
        built.module_app,
        built.runtime_roles,
        shutdown_signal(),
    )
    .await;
    Ok(())
}
