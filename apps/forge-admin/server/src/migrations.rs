//! Versioned product schema. Host versions 1–N are frozen snapshots; plugins
//! contribute additive fragments via [`AdminPluginBag::push_migration`]
//! (convention: plugin `version` ≥ 100 to avoid colliding with host ids).
//!
//! Historical note: `orders` DDL landed in host migrations 1/4/5/8 while the
//! sample plugin still lived under `crates/`. Those versions stay frozen for
//! existing databases even though the plugin now lives in repo-root `plugins/`.

use forge_data::{Migration, Migrator};
use forge_data_postgres::{PgDatabase, PgMigrationStore};
use forge_plugin_api::AdminPluginBag;

const ORDERS_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS orders (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    qty INT NOT NULL DEFAULT 0,
    owner_id TEXT,
    site TEXT,
    dept_id TEXT,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    version BIGINT NOT NULL DEFAULT 1
);
"#;

fn product_schema_sql() -> String {
    [
        forge_auth::PG_SCHEMA_SQL,
        forge_admin_runtime::PG_AUDIT_SCHEMA_SQL,
        forge_jobs::PG_JOBS_SCHEMA_SQL,
        forge_plugin_storage::PG_FILES_SCHEMA_SQL,
        forge_plugin_system::PG_CATALOG_SCHEMA_SQL,
        forge_plugin_task::PG_SCHEDULES_SCHEMA_SQL,
        ORDERS_SCHEMA_SQL,
    ]
    .join("\n")
}

/// Apply pending migrations (advisory-locked, version-recorded).
pub async fn run(db: &PgDatabase) -> Result<(), String> {
    let store = PgMigrationStore::new(db.clone());
    let migrator = Migrator::new(vec![
        Migration::new(1, "init", product_schema_sql()),
        Migration::new(
            2,
            "login-lockout",
            forge_auth::LOGIN_ATTEMPTS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            3,
            "login-captcha",
            forge_plugin_system::PG_CAPTCHA_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            4,
            "orders-dept-scope",
            "ALTER TABLE orders ADD COLUMN IF NOT EXISTS dept_id TEXT;
             UPDATE orders SET dept_id = 'root' WHERE dept_id IS NULL;"
                .to_string(),
        ),
        Migration::new(
            5,
            "orders-soft-delete",
            "ALTER TABLE orders ADD COLUMN IF NOT EXISTS deleted BOOLEAN NOT NULL DEFAULT FALSE;"
                .to_string(),
        ),
        Migration::new(
            6,
            "notifications",
            forge_plugin_system::PG_NOTIFICATIONS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            7,
            "idempotency",
            forge_plugin_system::PG_IDEMPOTENCY_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            8,
            "orders-optimistic-lock",
            "ALTER TABLE orders ADD COLUMN IF NOT EXISTS version BIGINT NOT NULL DEFAULT 1;"
                .to_string(),
        ),
        Migration::new(
            9,
            "job-schedule-fire-ledger",
            forge_plugin_task::PG_SCHEDULE_FIRES_SCHEMA_SQL.to_string(),
        ),
    ])
    .map_err(|e| e.to_string())?;
    migrator.up(&store).await.map_err(|e| e.to_string())?;
    Ok(())
}

/// Apply plugin [`MigrationFragment`]s after the host bag is assembled.
pub async fn run_plugin(db: &PgDatabase, bag: &AdminPluginBag) -> Result<(), String> {
    let frags = bag.sorted_migrations();
    if frags.is_empty() {
        return Ok(());
    }
    let migrations: Vec<_> = frags
        .into_iter()
        .map(|f| {
            Migration::new(
                f.version,
                format!("{}:{}", f.plugin_id, f.name),
                f.sql.to_string(),
            )
        })
        .collect();
    let store = PgMigrationStore::new(db.clone());
    let migrator = Migrator::new(migrations).map_err(|e| e.to_string())?;
    migrator.up(&store).await.map_err(|e| e.to_string())?;
    Ok(())
}
