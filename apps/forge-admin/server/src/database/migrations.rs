//! Versioned product schema. Host versions 1–N are frozen snapshots.
//!
//! Module-owned fragments arrive through [`MigrationContribution`] and apply under
//! namespaced ledger keys `(module_id, local_version)`. Host rows use `forge.host`.

use std::collections::BTreeMap;

use forge_admin_runtime::MigrationFragment;
use forge_data::{
    guard_module_removal, Migration, MigrationOwner, Migrator, NamespacedMigrationSet,
    NamespacedMigrator, HOST_LEDGER_MODULE_ID,
};
use forge_data_postgres::{list_applied_module_ids, PgDatabase, PgMigrationStore};

// LEGACY (frozen): orders DDL was baked into host ledger versions 1/4/5/8 before
// MigrationContribution fragments. Do **not** add new business tables here —
// new Modules must ship DDL via `MigrationContribution` (see forge-module-crm).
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

/// Remap historical extension owner ids onto Module ids (post ADR-021).
const OWNER_ID_MODULE_REMAP_SQL: &str = r#"
UPDATE forge_menus SET owner_id = 'forge.module.orders'
 WHERE owner_id IN ('forge.extension.orders', 'forge.plugin.orders', 'orders');
UPDATE forge_menus SET owner_id = 'forge.module.crm'
 WHERE owner_id IN ('forge.extension.crm', 'forge.plugin.crm', 'crm');
"#;

/// Additive inbox columns for forge-module-messaging (host owns forge_notifications DDL).
const NOTIFICATIONS_MESSAGING_COLUMNS_SQL: &str = r#"
ALTER TABLE forge_notifications ADD COLUMN IF NOT EXISTS category TEXT NOT NULL DEFAULT 'system';
ALTER TABLE forge_notifications ADD COLUMN IF NOT EXISTS campaign_id TEXT;
ALTER TABLE forge_notifications ADD COLUMN IF NOT EXISTS source_module TEXT;
ALTER TABLE forge_notifications ADD COLUMN IF NOT EXISTS payload_json JSONB;
CREATE INDEX IF NOT EXISTS forge_notifications_campaign_idx
    ON forge_notifications(campaign_id);
"#;

const NOTIFICATIONS_RECIPIENT_KIND_SEQ_SQL: &str = r#"
-- SEQUENCE must precede nextval default / backfill.
ALTER TABLE forge_notifications
    ADD COLUMN IF NOT EXISTS recipient_kind TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE forge_notifications ADD COLUMN IF NOT EXISTS seq BIGINT;
CREATE SEQUENCE IF NOT EXISTS forge_notifications_seq;
ALTER TABLE forge_notifications ALTER COLUMN seq SET DEFAULT nextval('forge_notifications_seq');

DO $$
DECLARE r RECORD;
BEGIN
    FOR r IN SELECT id FROM forge_notifications WHERE seq IS NULL
             ORDER BY created_at, id LOOP
        UPDATE forge_notifications SET seq = nextval('forge_notifications_seq') WHERE id = r.id;
    END LOOP;
END $$;

ALTER TABLE forge_notifications ALTER COLUMN seq SET NOT NULL;
CREATE INDEX IF NOT EXISTS forge_notifications_recipient_seq_idx
    ON forge_notifications (recipient_kind, user_id, seq);
CREATE INDEX IF NOT EXISTS forge_notifications_recipient_unread_idx
    ON forge_notifications (recipient_kind, user_id, read_at, created_at DESC);
"#;

const JOBS_CLAIM_FENCING_SQL: &str = r#"
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS deliveries INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS lease_token TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS schedule_id TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS last_error TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS last_failed_at TIMESTAMPTZ;
UPDATE forge_jobs SET status = 'running' WHERE locked_until > NOW();
UPDATE forge_jobs
SET status = 'pending', locked_until = NULL, lease_token = NULL
WHERE status = 'running' AND (locked_until IS NULL OR locked_until <= NOW());
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM forge_jobs
    WHERE status IN ('pending','running') AND unique_key IS NOT NULL
    GROUP BY unique_key HAVING COUNT(*) > 1
  ) THEN
    RAISE EXCEPTION 'duplicate active unique_key; resolve before migration 25';
  END IF;
END $$;
DROP INDEX IF EXISTS forge_jobs_unique_pending_idx;
CREATE UNIQUE INDEX IF NOT EXISTS forge_jobs_unique_pending_idx
  ON forge_jobs (unique_key)
  WHERE status IN ('pending','running') AND unique_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS forge_jobs_claim_priority_idx
  ON forge_jobs (priority DESC, available_at, created_at)
  WHERE status = 'pending';
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS deliveries INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS enqueued_at TIMESTAMPTZ;
"#;

const JOBS_DURABLE_SCHEDULES_SQL: &str = r#"
ALTER TABLE forge_job_schedules
  ADD COLUMN IF NOT EXISTS next_fire_at TIMESTAMPTZ NOT NULL DEFAULT NOW();
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS leased_until TIMESTAMPTZ;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS lease_token TEXT;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS last_fire_at TIMESTAMPTZ;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS last_error TEXT;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS last_error_at TIMESTAMPTZ;
ALTER TABLE forge_job_schedules
  ADD COLUMN IF NOT EXISTS misfire_policy TEXT NOT NULL DEFAULT 'catch_up_once';
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS priority INT NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS forge_job_schedules_due_idx
  ON forge_job_schedules (next_fire_at) WHERE enabled;
DROP TABLE IF EXISTS forge_job_schedule_fires;
"#;

const JOBS_SCHEDULE_REBASELINE_SQL: &str = r#"
ALTER TABLE forge_job_schedules
  ADD COLUMN IF NOT EXISTS needs_rebaseline BOOLEAN NOT NULL DEFAULT FALSE;
UPDATE forge_job_schedules SET needs_rebaseline = TRUE;
"#;

const JOBS_RUN_HISTORY_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_job_runs (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    name TEXT NOT NULL,
    attempt INT NOT NULL DEFAULT 0,
    delivery INT NOT NULL DEFAULT 1,
    worker_id TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    scheduled_for TIMESTAMPTZ,
    started_at TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ,
    duration_ms BIGINT,
    error TEXT,
    trace_id TEXT,
    schedule_id TEXT
);
CREATE INDEX IF NOT EXISTS forge_job_runs_job_id_idx ON forge_job_runs (job_id);
CREATE INDEX IF NOT EXISTS forge_job_runs_status_started_idx
  ON forge_job_runs (status, started_at DESC);
CREATE INDEX IF NOT EXISTS forge_job_runs_finished_idx
  ON forge_job_runs (finished_at)
  WHERE finished_at IS NOT NULL;
"#;

fn product_schema_sql() -> String {
    [
        forge_auth::PG_SCHEMA_SQL,
        forge_admin_runtime::PG_AUDIT_SCHEMA_SQL,
        forge_jobs::PG_JOBS_SCHEMA_SQL,
        forge_module_storage::PG_FILES_SCHEMA_SQL,
        forge_module_system::PG_CATALOG_SCHEMA_SQL,
        forge_module_task::PG_SCHEDULES_SCHEMA_SQL,
        ORDERS_SCHEMA_SQL,
    ]
    .join("\n")
}

fn host_migrations() -> Vec<Migration> {
    #[allow(unused_mut)]
    let mut migrations = vec![
        Migration::new(1, "init", product_schema_sql()),
        Migration::new(
            2,
            "login-lockout",
            forge_auth::LOGIN_ATTEMPTS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            3,
            "login-captcha",
            forge_module_system::PG_CAPTCHA_SCHEMA_SQL.to_string(),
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
            forge_module_system::PG_NOTIFICATIONS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            7,
            "idempotency",
            forge_module_system::PG_IDEMPOTENCY_SCHEMA_SQL.to_string(),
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
            forge_module_task::PG_SCHEDULE_FIRES_SCHEMA_SQL.to_string(),
        ),
        Migration::new(10, "menu-owner-id-remap", OWNER_ID_REMAP_SQL.to_string()),
        Migration::new(
            11,
            "saved-views",
            forge_module_system::PG_SAVED_VIEWS_SCHEMA_SQL.to_string(),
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
            forge_module_storage::PG_UPLOAD_INTENTS_SCHEMA_SQL.to_string(),
        ),
        Migration::new(
            15,
            "menu-owner-id-module-remap",
            OWNER_ID_MODULE_REMAP_SQL.to_string(),
        ),
        Migration::new(
            16,
            "notifications-messaging-columns",
            NOTIFICATIONS_MESSAGING_COLUMNS_SQL.to_string(),
        ),
        // Versions 17/18 were historical Host assistant/KB SQL; ownership is now
        // forge.module.assistant fragments. Keep 19 contiguous for applied ledgers.
        Migration::new(
            19,
            "menu-presentation-fields",
            forge_module_system::MENU_PRESENTATION_SQL.to_string(),
        ),
        Migration::new(
            20,
            "file-storage-backend-identity",
            forge_module_storage::PG_FILE_BACKEND_IDENTITY_SQL.to_string(),
        ),
        Migration::new(
            21,
            "file-intent-cleanup-state",
            forge_module_storage::PG_INTENT_CLEANUP_SQL.to_string(),
        ),
        Migration::new(
            22,
            "notifications-inbox-category-index",
            "CREATE INDEX IF NOT EXISTS forge_notifications_category_idx
                ON forge_notifications(user_id, category, created_at DESC);"
                .to_string(),
        ),
        // Role model v2 + menu buttons. Versions 1/19 are frozen snapshots:
        // post-freeze DDL only ever arrives as a new version like this one.
        Migration::new(
            23,
            "rbac-v2-menu-buttons",
            format!(
                "{}\n{}",
                forge_module_system::RBAC_V2_SQL,
                forge_module_system::MENU_BUTTONS_SQL
            ),
        ),
        // Role id lookups (`roles_for_menu`, `menu_ids @> ...`) on a GIN index.
        // Append-only: 23's text is frozen once applied.
        Migration::new(
            24,
            "rbac-v2-role-menu-ids-gin",
            forge_module_system::RBAC_V2_INDEX_SQL.to_string(),
        ),
        Migration::new(25, "jobs-claim-fencing", JOBS_CLAIM_FENCING_SQL.to_string()),
        Migration::new(
            26,
            "jobs-durable-schedules",
            JOBS_DURABLE_SCHEDULES_SQL.to_string(),
        ),
        Migration::new(27, "jobs-run-history", JOBS_RUN_HISTORY_SQL.to_string()),
        Migration::new(
            28,
            "jobs-schedule-rebaseline-marker",
            JOBS_SCHEDULE_REBASELINE_SQL.to_string(),
        ),
        Migration::new(
            29,
            "notifications-recipient-kind-seq",
            NOTIFICATIONS_RECIPIENT_KIND_SEQ_SQL.to_string(),
        ),
    ];
    migrations
}

/// Module fragments compiled into this binary (used by tests / CLI without ModuleApp).
pub fn compiled_module_fragments() -> Vec<MigrationFragment> {
    #[allow(unused_mut)] // extended under optional features
    let mut out = Vec::new();
    out.extend(
        forge_admin_runtime::MigrationContribution::from_fragments(
            forge_module_storage::MODULE_ID,
            forge_module_storage::migration_fragments(),
        )
        .fragments,
    );
    #[cfg(feature = "crm")]
    {
        out.extend(
            forge_admin_runtime::MigrationContribution::from_fragments(
                "forge.module.crm",
                forge_module_crm::migration_fragments(),
            )
            .fragments,
        );
    }
    #[cfg(feature = "module-assistant")]
    {
        out.extend(
            forge_admin_runtime::MigrationContribution::from_fragments(
                forge_module_assistant::MODULE_ID,
                forge_module_assistant::migration_fragments(),
            )
            .fragments,
        );
    }
    out
}

fn group_module_sets(
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<Vec<NamespacedMigrationSet>, String> {
    let mut by_module: BTreeMap<String, Vec<Migration>> = BTreeMap::new();
    for fragment in module_fragments {
        let module_id = fragment.module_id.trim().to_string();
        if module_id.is_empty() {
            return Err("migration fragment missing module_id".into());
        }
        if module_id == HOST_LEDGER_MODULE_ID {
            return Err(format!(
                "module_id `{HOST_LEDGER_MODULE_ID}` is reserved for the host ledger"
            ));
        }
        by_module
            .entry(module_id)
            .or_default()
            .push(fragment.into_migration());
    }
    Ok(by_module
        .into_iter()
        .map(|(module_id, migrations)| NamespacedMigrationSet {
            module_id,
            migrations,
        })
        .collect())
}

/// Apply host ledger + Module fragments under namespaced owners (advisory-locked).
pub async fn run_with_fragments(
    db: &PgDatabase,
    module_fragments: impl IntoIterator<Item = MigrationFragment>,
) -> Result<(), String> {
    let module_sets = group_module_sets(module_fragments)?;
    // Validate namespaces (duplicate local versions within a module, reserved ids).
    let _plan = NamespacedMigrator::new(host_migrations(), module_sets.clone())
        .map_err(|e| e.to_string())?;

    let host_store = PgMigrationStore::for_owner(db.clone(), MigrationOwner::host_ledger());
    let host_migrator = Migrator::new(host_migrations()).map_err(|e| e.to_string())?;
    host_migrator
        .up(&host_store)
        .await
        .map_err(|e| e.to_string())?;

    // Modules in deterministic BTreeMap order (profile Seam topo already validated).
    for set in module_sets {
        let store =
            PgMigrationStore::for_owner(db.clone(), MigrationOwner::module(set.module_id.clone()));
        let migrator = Migrator::new(set.migrations).map_err(|e| e.to_string())?;
        migrator.up(&store).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Apply pending migrations using host ledger + all compiled Module fragments.
pub async fn run(db: &PgDatabase) -> Result<(), String> {
    run_with_fragments(db, compiled_module_fragments()).await
}

/// Fail closed when the ledger still has Module migrations for ids absent from the profile.
pub async fn assert_removal_guard(
    db: &PgDatabase,
    profile_module_ids: &[String],
) -> Result<(), String> {
    let ledger_ids = list_applied_module_ids(db)
        .await
        .map_err(|e| e.to_string())?;
    guard_module_removal(&ledger_ids, profile_module_ids).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::host_migrations;

    /// The host ledger is append-only: versions ascend without duplicates, and
    /// frozen earlier rows keep their text while the newest migration sits last.
    #[test]
    fn host_ledger_is_append_only_and_preserves_frozen_text() {
        let migrations = host_migrations();
        let versions: Vec<i64> = migrations.iter().map(|m| m.version).collect();
        let mut sorted = versions.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(versions, sorted, "host versions must ascend and be unique");

        let last = migrations.last().expect("host ledger is never empty");
        assert_eq!(last.version, 29);
        assert_eq!(last.name, "notifications-recipient-kind-seq");
        assert!(last.up_sql.contains("forge_notifications_seq"));
        assert!(last.up_sql.contains("recipient_kind"));

        let rebaseline = migrations
            .iter()
            .find(|m| m.version == 28)
            .expect("migration 28 must stay in the ledger");
        assert_eq!(rebaseline.name, "jobs-schedule-rebaseline-marker");
        assert!(rebaseline.up_sql.contains("needs_rebaseline BOOLEAN"));

        let schedules = migrations
            .iter()
            .find(|m| m.version == 26)
            .expect("migration 26 must stay in the ledger");
        assert_eq!(schedules.name, "jobs-durable-schedules");
        assert!(schedules
            .up_sql
            .contains("DROP TABLE IF EXISTS forge_job_schedule_fires"));

        let run_history = migrations
            .iter()
            .find(|m| m.version == 27)
            .expect("migration 27 must stay in the ledger");
        assert_eq!(run_history.name, "jobs-run-history");

        let frozen = migrations
            .iter()
            .find(|m| m.version == 23)
            .expect("migration 23 must stay in the ledger");
        assert_eq!(frozen.name, "rbac-v2-menu-buttons");

        let rbac_index = migrations
            .iter()
            .find(|m| m.version == 24)
            .expect("migration 24 must stay in the ledger");
        assert_eq!(rbac_index.name, "rbac-v2-role-menu-ids-gin");

        let fencing = migrations
            .iter()
            .find(|m| m.version == 25)
            .expect("migration 25 must stay in the ledger");
        assert_eq!(fencing.name, "jobs-claim-fencing");
    }
}

#[cfg(test)]
mod db_tests {
    use super::{host_migrations, run, JOBS_CLAIM_FENCING_SQL};
    use forge_data_postgres::PgDatabase;
    use serde_json::json;

    /// Real ledger run: migration 24 must apply (and record itself) on an
    /// existing database whose ledger already covers 1–23.
    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn rbac_v2_index_migration_applies_through_the_host_ledger() {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        run(&db).await.expect("host migrations");
        let applied: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM forge_schema_migrations
             WHERE version = 24 AND name = 'rbac-v2-role-menu-ids-gin')",
        )
        .fetch_one(db.pool())
        .await
        .expect("ledger probe");
        assert!(applied, "host migration 24 must be recorded in the ledger");
        let indexed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_indexes
             WHERE indexname = 'forge_roles_menu_ids_gin')",
        )
        .fetch_one(db.pool())
        .await
        .expect("index probe");
        assert!(indexed, "forge_roles_menu_ids_gin must exist");
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn jobs_claim_fencing_migration_applies_through_the_host_ledger() {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        run(&db).await.expect("host migrations");

        let applied: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM forge_schema_migrations
             WHERE version = 25 AND name = 'jobs-claim-fencing')",
        )
        .fetch_one(db.pool())
        .await
        .expect("ledger probe");
        assert!(applied, "host migration 25 must be recorded");

        for column in ["deliveries", "lease_token", "schedule_id"] {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM information_schema.columns
                    WHERE table_name = 'forge_jobs' AND column_name = $1
                 )",
            )
            .bind(column)
            .fetch_one(db.pool())
            .await
            .expect("column probe");
            assert!(exists, "forge_jobs.{column} must exist");
        }

        let index_def: String = sqlx::query_scalar(
            "SELECT indexdef FROM pg_indexes
             WHERE indexname = 'forge_jobs_unique_pending_idx'",
        )
        .fetch_one(db.pool())
        .await
        .expect("index probe");
        assert!(!index_def.contains("locked_until"), "{index_def}");
        assert!(index_def.contains("running"), "{index_def}");

        let sql = host_migrations()
            .into_iter()
            .find(|m| m.version == 25)
            .expect("migration 25")
            .up_sql;
        assert!(sql.contains("duplicate active unique_key"));
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn expired_running_is_reclaimed_after_migration_backfill() {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        run(&db).await.expect("host migrations");

        let marker = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let expired = format!("mig_expired_{marker}");
        let live = format!("mig_live_{marker}");
        for (id, offset) in [(&expired, "-1 minute"), (&live, "1 minute")] {
            sqlx::query(
                "INSERT INTO forge_jobs
                    (id, name, payload, attempt, status, locked_until, available_at)
                 VALUES ($1, 'mig', $2, 1, 'running', NOW() + $3::interval, NOW())",
            )
            .bind(id)
            .bind(json!({}))
            .bind(offset)
            .execute(db.pool())
            .await
            .expect("seed");
        }

        sqlx::raw_sql(JOBS_CLAIM_FENCING_SQL)
            .execute(db.pool())
            .await
            .expect("backfill");

        let expired_status: String =
            sqlx::query_scalar("SELECT status FROM forge_jobs WHERE id = $1")
                .bind(&expired)
                .fetch_one(db.pool())
                .await
                .expect("expired status");
        let live_status: String = sqlx::query_scalar("SELECT status FROM forge_jobs WHERE id = $1")
            .bind(&live)
            .fetch_one(db.pool())
            .await
            .expect("live status");
        assert_eq!(expired_status, "pending");
        assert_eq!(live_status, "running");

        for id in [&expired, &live] {
            sqlx::query("DELETE FROM forge_jobs WHERE id = $1")
                .bind(id)
                .execute(db.pool())
                .await
                .expect("cleanup");
        }
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn jobs_durable_schedules_migration_applies() {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        run(&db).await.expect("host migrations");

        let applied: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM forge_schema_migrations
             WHERE version = 26 AND name = 'jobs-durable-schedules')",
        )
        .fetch_one(db.pool())
        .await
        .expect("ledger probe");
        assert!(applied);

        for column in [
            "next_fire_at",
            "leased_until",
            "lease_token",
            "misfire_policy",
            "needs_rebaseline",
        ] {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM information_schema.columns
                    WHERE table_name = 'forge_job_schedules' AND column_name = $1
                 )",
            )
            .bind(column)
            .fetch_one(db.pool())
            .await
            .expect("column probe");
            assert!(exists, "forge_job_schedules.{column} must exist");
        }

        let fire_ledger: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables
             WHERE table_name = 'forge_job_schedule_fires')",
        )
        .fetch_one(db.pool())
        .await
        .expect("table probe");
        assert!(!fire_ledger, "fire ledger must be dropped");
    }

    #[tokio::test]
    #[ignore = "requires FORGE_DATABASE_URL"]
    async fn jobs_claim_fencing_duplicate_guard_fails_closed() {
        let Ok(url) = std::env::var("FORGE_DATABASE_URL") else {
            return;
        };
        let db = PgDatabase::connect(&url).await.expect("connect");
        run(&db).await.expect("host migrations");

        let marker = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let mut tx = db.pool().begin().await.expect("begin");
        sqlx::query("DROP INDEX IF EXISTS forge_jobs_unique_pending_idx")
            .execute(&mut *tx)
            .await
            .expect("drop index");
        for n in 0..2 {
            sqlx::query(
                "INSERT INTO forge_jobs
                    (id, name, payload, attempt, status, unique_key, available_at)
                 VALUES ($1, 'dup', '{}'::jsonb, 0, 'pending', $2, NOW())",
            )
            .bind(format!("dup_{marker}_{n}"))
            .bind(format!("dup-key-{marker}"))
            .execute(&mut *tx)
            .await
            .expect("seed duplicate");
        }
        let error = sqlx::raw_sql(JOBS_CLAIM_FENCING_SQL)
            .execute(&mut *tx)
            .await
            .expect_err("duplicate active unique_key must fail closed");
        assert!(
            error.to_string().contains("duplicate active unique_key"),
            "{error}"
        );
        tx.rollback().await.expect("rollback");
    }
}
