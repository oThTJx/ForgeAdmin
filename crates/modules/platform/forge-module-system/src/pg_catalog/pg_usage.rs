//! PostgreSQL usage metering (W7-3).

use super::*;
use crate::usage::UsageEvent;

impl PgCatalog {
    /// Record one event; `false` means it was already present (replay).
    pub async fn record_usage(&self, event: &UsageEvent) -> CatalogResult<bool> {
        let inserted = sqlx::query(
            "INSERT INTO forge_usage_events
                (tenant_id, tenant_product_id, event_id, metric, amount, occurred_at_unix)
             SELECT i.tenant_id, $1, $2, $3, $4, $5
             FROM forge_tenant_product_instances i
             WHERE i.id = $1
             ON CONFLICT (tenant_product_id, event_id) DO NOTHING",
        )
        .bind(&event.tenant_product_id)
        .bind(&event.id)
        .bind(&event.metric)
        .bind(event.amount as i64)
        .bind(event.occurred_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(catalog_db)?;
        if inserted.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO forge_usage_daily (tenant_id, tenant_product_id, metric, day, total)
             SELECT i.tenant_id, $1, $2, (to_timestamp($3) AT TIME ZONE 'UTC')::date, $4
             FROM forge_tenant_product_instances i
             WHERE i.id = $1
             ON CONFLICT (tenant_product_id, metric, day) DO UPDATE SET
                total = forge_usage_daily.total + EXCLUDED.total",
        )
        .bind(&event.tenant_product_id)
        .bind(&event.metric)
        .bind(event.occurred_at_unix as i64)
        .bind(event.amount as i64)
        .execute(self.db.pool())
        .await
        .map_err(catalog_db)?;
        Ok(true)
    }

    pub async fn usage_total(&self, tenant_product_id: &str, metric: &str) -> CatalogResult<u64> {
        use sqlx::Row;
        let row = sqlx::query(
            "SELECT COALESCE(SUM(amount), 0)::bigint AS total FROM forge_usage_events
             WHERE tenant_product_id = $1 AND metric = $2",
        )
        .bind(tenant_product_id)
        .bind(metric)
        .fetch_one(self.db.pool())
        .await
        .map_err(catalog_db)?;
        let total: i64 = row.try_get("total").map_err(map)?;
        Ok(total.max(0) as u64)
    }
}
