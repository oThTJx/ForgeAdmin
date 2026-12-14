use crate::catalog::*;
use super::*;

impl DictionaryStore for PgCatalog {
    fn list_dict_types(&self) -> CatalogFuture<'_, Vec<DictTypeRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, String, String)>(
                "SELECT id, code, name FROM forge_dict_types ORDER BY code",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(|(id, code, name)| DictTypeRecord { id, code, name })
                .collect())
        })
    }
    fn save_dict_type(&self, row: DictTypeRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_dict_types (id, code, name) VALUES ($1,$2,$3)
                 ON CONFLICT (id) DO UPDATE SET code = EXCLUDED.code, name = EXCLUDED.name",
            )
            .bind(&row.id)
            .bind(&row.code)
            .bind(&row.name)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn delete_dict_type(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_dict_types WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn list_dict_items(&self, type_code: Option<String>) -> CatalogFuture<'_, Vec<DictItemRecord>> {
        Box::pin(async move {
            let rows = if let Some(code) = type_code {
                sqlx::query_as::<_, (String, String, String, JsonValue, String, i32)>(
                    "SELECT id, type_code, label, label_i18n, value, sort FROM forge_dict_items
                     WHERE type_code = $1 ORDER BY sort, label",
                )
                .bind(code)
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?
            } else {
                sqlx::query_as::<_, (String, String, String, JsonValue, String, i32)>(
                    "SELECT id, type_code, label, label_i18n, value, sort FROM forge_dict_items
                     ORDER BY sort, label",
                )
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?
            };
            Ok(rows
                .into_iter()
                .map(
                    |(id, type_code, label, label_i18n, value, sort)| DictItemRecord {
                        id,
                        type_code,
                        label,
                        label_i18n: serde_json::from_value(label_i18n).unwrap_or_default(),
                        value,
                        sort,
                    },
                )
                .collect())
        })
    }
    fn save_dict_item(&self, row: DictItemRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_dict_items (id, type_code, label, label_i18n, value, sort)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    type_code = EXCLUDED.type_code,
                    label = EXCLUDED.label,
                    label_i18n = EXCLUDED.label_i18n,
                    value = EXCLUDED.value,
                    sort = EXCLUDED.sort",
            )
            .bind(&row.id)
            .bind(&row.type_code)
            .bind(&row.label)
            .bind(json!(row.label_i18n))
            .bind(&row.value)
            .bind(row.sort)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn delete_dict_item(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_dict_items WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }
}
