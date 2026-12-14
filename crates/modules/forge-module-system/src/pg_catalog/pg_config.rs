use crate::catalog::*;
use super::*;

impl ConfigStore for PgCatalog {
    fn list_params(&self) -> CatalogFuture<'_, Vec<ParamRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, String, String, Option<String>)>(
                "SELECT id, param_key, param_value, remark FROM forge_params ORDER BY param_key",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(|(id, key, value, remark)| ParamRecord {
                    id,
                    key,
                    value,
                    remark,
                })
                .collect())
        })
    }
    fn save_param(&self, row: ParamRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_params (id, param_key, param_value, remark)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (id) DO UPDATE SET
                    param_key = EXCLUDED.param_key,
                    param_value = EXCLUDED.param_value,
                    remark = EXCLUDED.remark",
            )
            .bind(&row.id)
            .bind(&row.key)
            .bind(&row.value)
            .bind(&row.remark)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn delete_param(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_params WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn config_revision(&self) -> u64 {
        self.config_revision.load(Ordering::Relaxed)
    }
    fn invalidate_config_cache(&self) {
        self.config_revision.fetch_add(1, Ordering::Relaxed);
    }
}
