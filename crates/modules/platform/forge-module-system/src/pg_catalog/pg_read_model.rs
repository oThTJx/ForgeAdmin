//! Tenant projection read/write (W8-1b).

use super::*;
use crate::read_model::{ReadModelProduct, ReadModelTenant};

impl PgCatalog {
    /// Idempotent projection upsert; replaying a refresh never duplicates rows.
    pub async fn upsert_read_model_tenant(
        &self,
        row: ReadModelTenant,
    ) -> CatalogResult<()> {
        sqlx::query(
            "INSERT INTO forge_read_model_tenant
                (tenant_id, name, status, members, updated_at_unix)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (tenant_id) DO UPDATE SET
                name=EXCLUDED.name,
                status=EXCLUDED.status,
                members=EXCLUDED.members,
                updated_at_unix=EXCLUDED.updated_at_unix",
        )
        .bind(&row.tenant_id)
        .bind(&row.name)
        .bind(&row.status)
        .bind(row.members as i64)
        .bind(row.updated_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(catalog_db)?;
        Ok(())
    }

    pub async fn read_model_tenants(&self) -> CatalogResult<Vec<ReadModelTenant>> {
        let rows = sqlx::query(
            "SELECT tenant_id, name, status, members, updated_at_unix
             FROM forge_read_model_tenant ORDER BY tenant_id ASC",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(catalog_db)?;
        Ok(rows
            .into_iter()
            .map(|row| ReadModelTenant {
                tenant_id: row.get("tenant_id"),
                name: row.get("name"),
                status: row.get("status"),
                members: row.get::<i64, _>("members") as u64,
                updated_at_unix: row.get::<i64, _>("updated_at_unix") as u64,
            })
            .collect())
    }

    /// Idempotent product projection upsert (one row per tenant product instance).
    pub async fn upsert_read_model_product(
        &self,
        row: ReadModelProduct,
    ) -> CatalogResult<()> {
        sqlx::query(
            "INSERT INTO forge_read_model_product
                (id, tenant_id, product_id, status, updated_at_unix)
             VALUES ($1,$2,$3,$4,$5)
             ON CONFLICT (id) DO UPDATE SET
                tenant_id=EXCLUDED.tenant_id,
                product_id=EXCLUDED.product_id,
                status=EXCLUDED.status,
                updated_at_unix=EXCLUDED.updated_at_unix",
        )
        .bind(&row.id)
        .bind(&row.tenant_id)
        .bind(&row.product_id)
        .bind(&row.status)
        .bind(row.updated_at_unix as i64)
        .execute(self.db.pool())
        .await
        .map_err(catalog_db)?;
        Ok(())
    }

    pub async fn read_model_products(&self) -> CatalogResult<Vec<ReadModelProduct>> {
        let rows = sqlx::query(
            "SELECT id, tenant_id, product_id, status, updated_at_unix
             FROM forge_read_model_product ORDER BY id ASC",
        )
        .fetch_all(self.db.pool())
        .await
        .map_err(catalog_db)?;
        Ok(rows
            .into_iter()
            .map(|row| ReadModelProduct {
                id: row.get("id"),
                tenant_id: row.get("tenant_id"),
                product_id: row.get("product_id"),
                status: row.get("status"),
                updated_at_unix: row.get::<i64, _>("updated_at_unix") as u64,
            })
            .collect())
    }
}
