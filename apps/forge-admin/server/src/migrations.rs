//! Versioned product schema. Host versions 1–N are frozen snapshots.
//!
//! Business extension DDL that historically arrived via plugin fragments
//! (CRM 100/101) is now owned by the host migrator under the same version
//! numbers so existing databases keep a single linear history.
//!
//! Historical note: `orders` DDL landed in host migrations 1/4/5/8 while the
//! sample still lived under `crates/`. Those versions stay frozen.

use forge_data::{Migration, Migrator};
use forge_data_postgres::{PgDatabase, PgMigrationStore};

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

const OWNER_ID_REMAP_SQL: &str = r#"
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM information_schema.columns
     WHERE table_name = 'forge_menus' AND column_name = 'plugin_id'
  ) AND NOT EXISTS (
    SELECT 1 FROM information_schema.columns
     WHERE table_name = 'forge_menus' AND column_name = 'owner_id'
  ) THEN
    ALTER TABLE forge_menus RENAME COLUMN plugin_id TO owner_id;
  END IF;
END $$;
ALTER TABLE forge_menus ADD COLUMN IF NOT EXISTS owner_id TEXT;
UPDATE forge_menus SET owner_id = 'forge.module.system'
 WHERE owner_id IN ('forge.plugin.system', 'system');
UPDATE forge_menus SET owner_id = 'forge.module.task'
 WHERE owner_id IN ('forge.plugin.task', 'task');
UPDATE forge_menus SET owner_id = 'forge.module.storage'
 WHERE owner_id IN ('forge.plugin.storage', 'storage');
UPDATE forge_menus SET owner_id = 'forge.extension.orders'
 WHERE owner_id IN ('forge.plugin.orders', 'orders');
UPDATE forge_menus SET owner_id = 'forge.extension.crm'
 WHERE owner_id IN ('forge.plugin.crm', 'crm');
"#;

fn product_schema_sql() -> String {
    [
        forge_auth::PG_SCHEMA_SQL,
        forge_admin_runtime::PG_AUDIT_SCHEMA_SQL,
        forge_jobs::PG_JOBS_SCHEMA_SQL,
        forge_admin_storage::PG_FILES_SCHEMA_SQL,
        forge_admin_system::PG_CATALOG_SCHEMA_SQL,
        forge_admin_task::PG_SCHEDULES_SCHEMA_SQL,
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
            forge_admin_system::PG_CAPTCHA_SCHEMA_SQL.to_string(),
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
            forge_admin_system::PG_NOTIFICATIONS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            7,
            "idempotency",
            forge_admin_system::PG_IDEMPOTENCY_SCHEMA_SQL.to_string(),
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
            forge_admin_task::PG_SCHEDULE_FIRES_SCHEMA_SQL.to_string(),
        ),
        Migration::new(10, "menu-owner-id-remap", OWNER_ID_REMAP_SQL.to_string()),
        Migration::new(
            11,
            "saved-views",
            forge_admin_system::PG_SAVED_VIEWS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            12,
            "transactional-outbox",
            forge_events::PG_OUTBOX_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            13,
            "seed-history",
            forge_seed::PG_SEED_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            14,
            "file-upload-intents",
            forge_admin_storage::PG_UPLOAD_INTENTS_SCHEMA_SQL.to_string(),
        ),
        #[cfg(feature = "crm")]
        Migration::new(
            100,
            "forge.extension.crm:crm-init",
            forge_admin_crm::SCHEMA_SQL.to_string(),
        ),
        #[cfg(feature = "crm")]
        Migration::new(
            101,
            "forge.extension.crm:crm-scope-columns",
            forge_admin_crm::SCOPE_COLUMNS_SQL.to_string(),
        ),
    ])
    .map_err(|e| e.to_string())?;
    migrator.up(&store).await.map_err(|e| e.to_string())?;
    Ok(())
}
