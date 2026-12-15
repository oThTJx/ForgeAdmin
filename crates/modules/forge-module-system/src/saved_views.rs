//! System capability wiring for Admin saved views.

pub use forge_admin_runtime::{
    MemorySavedViewStore, SavedView, SavedViewCreate, SavedViewPatch, SavedViewStore,
    SavedViewVisibility, SAVED_VIEW_SHARE_PERMISSION,
};

use std::sync::Arc;

pub type SharedSavedViews = Arc<dyn SavedViewStore>;

#[cfg(feature = "postgres")]
pub use pg::{PgSavedViewStore, SCHEMA_SQL as PG_SAVED_VIEWS_SCHEMA_SQL};

#[cfg(feature = "postgres")]
mod pg {
    use forge_admin_runtime::{SavedView, SavedViewFuture, SavedViewStore, SavedViewVisibility};
    use forge_data_postgres::PgDatabase;
    use serde_json::Value;

    pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_saved_views (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    name TEXT NOT NULL,
    owner_user_id TEXT NOT NULL,
    visibility TEXT NOT NULL,
    columns JSONB NOT NULL DEFAULT '[]'::jsonb,
    filters JSONB NOT NULL DEFAULT 'null'::jsonb,
    sort JSONB NOT NULL DEFAULT '[]'::jsonb,
    schema_version INT NOT NULL,
    created_at_unix BIGINT NOT NULL,
    updated_at_unix BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_saved_views_resource_idx
    ON forge_saved_views(tenant_id, resource_id, name);
"#;

    type Row = (
        String,
        String,
        String,
        String,
        String,
        String,
        Value,
        Value,
        Value,
        i32,
        i64,
        i64,
    );

    fn tenant_scope() -> Result<String, forge_admin_runtime::AdminError> {
        forge_kernel::core::current_tenant_id()
            .map(|tenant| tenant.as_str().to_string())
            .ok_or_else(|| {
                forge_admin_runtime::AdminError::Message("tenant_required".to_string())
            })
    }

    fn map_sqlx(e: sqlx::Error) -> forge_admin_runtime::AdminError {
        forge_admin_runtime::AdminError::Message(format!("db: {e}"))
    }

    fn visibility_from(s: &str) -> SavedViewVisibility {
        match s {
            "shared" => SavedViewVisibility::Shared,
            _ => SavedViewVisibility::Private,
        }
    }

    fn visibility_to(v: SavedViewVisibility) -> &'static str {
        match v {
            SavedViewVisibility::Private => "private",
            SavedViewVisibility::Shared => "shared",
        }
    }

    fn row_to_view(r: Row) -> SavedView {
        let (
            id,
            _tenant_id,
            resource_id,
            name,
            owner_user_id,
            visibility,
            columns,
            filters,
            sort,
            schema_version,
            created_at_unix,
            updated_at_unix,
        ) = r;
        SavedView {
            id,
            resource_id,
            name,
            owner_user_id,
            visibility: visibility_from(&visibility),
            columns: serde_json::from_value(columns).unwrap_or_default(),
            filters,
            sort: serde_json::from_value(sort).unwrap_or_default(),
            schema_version: schema_version.max(0) as u32,
            created_at_unix: created_at_unix.max(0) as u64,
            updated_at_unix: updated_at_unix.max(0) as u64,
        }
    }

    pub struct PgSavedViewStore {
        db: PgDatabase,
    }

    impl PgSavedViewStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }

        pub async fn ensure_schema(&self) -> Result<(), String> {
            sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
                .execute(self.db.pool())
                .await
                .map_err(|e| e.to_string())?;
            Ok(())
        }
    }

    impl SavedViewStore for PgSavedViewStore {
        fn list_for_resource<'a>(
            &'a self,
            resource_id: &'a str,
        ) -> SavedViewFuture<'a, Vec<SavedView>> {
            Box::pin(async move {
                let tenant = tenant_scope()?;
                let rows = sqlx::query_as::<_, Row>(
                    "SELECT id, tenant_id, resource_id, name, owner_user_id, visibility,
                            columns, filters, sort, schema_version,
                            created_at_unix, updated_at_unix
                     FROM forge_saved_views
                     WHERE tenant_id = $1 AND resource_id = $2
                     ORDER BY name ASC, id ASC",
                )
                .bind(tenant)
                .bind(resource_id)
                .fetch_all(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(rows.into_iter().map(row_to_view).collect())
            })
        }

        fn get<'a>(&'a self, id: &'a str) -> SavedViewFuture<'a, Option<SavedView>> {
            Box::pin(async move {
                let tenant = tenant_scope()?;
                let row = sqlx::query_as::<_, Row>(
                    "SELECT id, tenant_id, resource_id, name, owner_user_id, visibility,
                            columns, filters, sort, schema_version,
                            created_at_unix, updated_at_unix
                     FROM forge_saved_views WHERE id = $1 AND tenant_id = $2",
                )
                .bind(id)
                .bind(tenant)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.map(row_to_view))
            })
        }

        fn upsert<'a>(&'a self, view: SavedView) -> SavedViewFuture<'a, SavedView> {
            Box::pin(async move {
                let tenant = tenant_scope()?;
                let columns =
                    serde_json::to_value(&view.columns).unwrap_or_else(|_| Value::Array(vec![]));
                let sort =
                    serde_json::to_value(&view.sort).unwrap_or_else(|_| Value::Array(vec![]));
                sqlx::query(
                    "INSERT INTO forge_saved_views
                       (id, tenant_id, resource_id, name, owner_user_id, visibility,
                        columns, filters, sort, schema_version,
                        created_at_unix, updated_at_unix)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)
                     ON CONFLICT (id) DO UPDATE SET
                       name = EXCLUDED.name,
                       visibility = EXCLUDED.visibility,
                       columns = EXCLUDED.columns,
                       filters = EXCLUDED.filters,
                       sort = EXCLUDED.sort,
                       schema_version = EXCLUDED.schema_version,
                       updated_at_unix = EXCLUDED.updated_at_unix
                     WHERE forge_saved_views.tenant_id = EXCLUDED.tenant_id",
                )
                .bind(&view.id)
                .bind(tenant)
                .bind(&view.resource_id)
                .bind(&view.name)
                .bind(&view.owner_user_id)
                .bind(visibility_to(view.visibility))
                .bind(columns)
                .bind(&view.filters)
                .bind(sort)
                .bind(view.schema_version as i32)
                .bind(view.created_at_unix as i64)
                .bind(view.updated_at_unix as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(view)
            })
        }

        fn delete<'a>(&'a self, id: &'a str) -> SavedViewFuture<'a, bool> {
            Box::pin(async move {
                let tenant = tenant_scope()?;
                let result =
                    sqlx::query("DELETE FROM forge_saved_views WHERE id = $1 AND tenant_id = $2")
                        .bind(id)
                        .bind(tenant)
                        .execute(self.db.pool())
                        .await
                        .map_err(map_sqlx)?;
                Ok(result.rows_affected() > 0)
            })
        }

        fn delete_by_resource<'a>(&'a self, resource_id: &'a str) -> SavedViewFuture<'a, u64> {
            Box::pin(async move {
                let tenant = tenant_scope()?;
                let result = sqlx::query(
                    "DELETE FROM forge_saved_views WHERE resource_id = $1 AND tenant_id = $2",
                )
                .bind(resource_id)
                .bind(tenant)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(result.rows_affected())
            })
        }
    }
}
