//! `forge_user_apps` PG store (ADR-030 §4.2).
//!
//! Shape rules match the CHECK constraints: `deployment` rows carry
//! `tenant_id IS NULL`, `tenant` rows always name a real tenant (never `''`).

use super::PgCatalog;
use crate::catalog::app_grants::{
    validate_grant_shape, AppGrantRecord, AppGrantScope, AppGrantStore,
};
use crate::catalog::CatalogFuture;
use sqlx::Row;

fn grant_from_row(row: &sqlx::postgres::PgRow) -> Result<AppGrantRecord, String> {
    let scope_raw: String = row.try_get("scope").map_err(|e| e.to_string())?;
    let scope = AppGrantScope::parse(&scope_raw)
        .ok_or_else(|| format!("forge_user_apps: unknown scope `{scope_raw}`"))?;
    Ok(AppGrantRecord {
        user_id: row.try_get("user_id").map_err(|e| e.to_string())?,
        app_key: row.try_get("app_key").map_err(|e| e.to_string())?,
        scope,
        tenant_id: row.try_get("tenant_id").map_err(|e| e.to_string())?,
        created_at_unix_ms: row
            .try_get::<i64, _>("created_at_unix_ms")
            .map_err(|e| e.to_string())? as u64,
    })
}

impl AppGrantStore for PgCatalog {
    fn list_app_grants(&self, user_id: String) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT user_id, app_key, scope, tenant_id, created_at_unix_ms
                 FROM forge_user_apps WHERE user_id = $1
                 ORDER BY app_key, scope, tenant_id",
            )
            .bind(&user_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            rows.iter().map(grant_from_row).collect()
        })
    }

    fn save_app_grant(&self, grant: AppGrantRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_grant_shape(grant.scope, grant.tenant_id.as_deref())?;
            sqlx::query(
                "INSERT INTO forge_user_apps
                    (user_id, app_key, scope, tenant_id, created_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5)
                 ON CONFLICT DO NOTHING",
            )
            .bind(&grant.user_id)
            .bind(&grant.app_key)
            .bind(grant.scope.as_str())
            .bind(&grant.tenant_id)
            .bind(grant.created_at_unix_ms as i64)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn delete_app_grant(
        &self,
        user_id: String,
        scope: AppGrantScope,
        tenant_id: Option<String>,
        app_key: String,
    ) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "DELETE FROM forge_user_apps
                 WHERE user_id = $1 AND app_key = $2 AND scope = $3
                   AND tenant_id IS NOT DISTINCT FROM $4",
            )
            .bind(&user_id)
            .bind(&app_key)
            .bind(scope.as_str())
            .bind(&tenant_id)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(())
        })
    }

    fn delete_app_grants_for_tenant(&self, tenant_id: String) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            let result = sqlx::query(
                "DELETE FROM forge_user_apps WHERE scope = 'tenant' AND tenant_id = $1",
            )
            .bind(&tenant_id)
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            Ok(result.rows_affected())
        })
    }

    fn list_app_grants_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT user_id, app_key, scope, tenant_id, created_at_unix_ms
                 FROM forge_user_apps WHERE scope = 'tenant' AND tenant_id = $1
                 ORDER BY app_key, user_id",
            )
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
            rows.iter().map(grant_from_row).collect()
        })
    }
}
