use crate::catalog::*;
use super::*;

impl TenantStore for PgCatalog {
    fn list_tenants(&self) -> CatalogFuture<'_, Vec<TenantRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT id, name, status, description, created_at, updated_at
                 FROM forge_tenants ORDER BY name ASC, id ASC",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(rows
                .into_iter()
                .map(|row| TenantRecord {
                    id: row.get("id"),
                    name: row.get("name"),
                    status: TenantStatus::parse(row.get::<String, _>("status").as_str())
                        .unwrap_or_default(),
                    description: row.get("description"),
                    created_at: row.get::<i64, _>("created_at") as u64,
                    updated_at: row.get::<i64, _>("updated_at") as u64,
                })
                .collect())
        })
    }
    fn get_tenant(&self, id: String) -> CatalogFuture<'_, Option<TenantRecord>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT id, name, status, description, created_at, updated_at
                 FROM forge_tenants WHERE id=$1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(row.map(|row| TenantRecord {
                id: row.get("id"),
                name: row.get("name"),
                status: TenantStatus::parse(row.get::<String, _>("status").as_str())
                    .unwrap_or_default(),
                description: row.get("description"),
                created_at: row.get::<i64, _>("created_at") as u64,
                updated_at: row.get::<i64, _>("updated_at") as u64,
            }))
        })
    }
    fn save_tenant(&self, tenant: TenantRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_tenants
                    (id, name, status, description, created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    name=EXCLUDED.name,
                    status=EXCLUDED.status,
                    description=EXCLUDED.description,
                    updated_at=EXCLUDED.updated_at",
            )
            .bind(&tenant.id)
            .bind(&tenant.name)
            .bind(tenant.status.as_str())
            .bind(&tenant.description)
            .bind(tenant.created_at as i64)
            .bind(tenant.updated_at as i64)
            .execute(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(())
        })
    }
    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_tenants WHERE id=$1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(catalog_db)?;
            Ok(())
        })
    }
}
