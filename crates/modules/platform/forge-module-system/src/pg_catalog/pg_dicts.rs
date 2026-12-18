use super::*;
use crate::catalog::*;
use serde_json::json;
use std::collections::BTreeMap;

impl DictionaryStore for PgCatalog {
    fn list_dict_types(&self) -> CatalogFuture<'_, Vec<DictTypeRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, String, String, String, Option<String>)>(
                "SELECT id, code, name, data_scope, tenant_id
                 FROM forge_dict_types ORDER BY code",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(|(id, code, name, data_scope, tenant_id)| DictTypeRecord {
                    id,
                    code,
                    name,
                    data_scope: RoleScope::parse_or_tenant(&data_scope),
                    tenant_id,
                })
                .collect())
        })
    }
    fn save_dict_type(&self, row: DictTypeRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_dict_types (id, code, name, data_scope, tenant_id)
                 VALUES ($1,$2,$3,$4,$5)
                 ON CONFLICT (id) DO UPDATE SET
                    code = EXCLUDED.code,
                    name = EXCLUDED.name,
                    data_scope = EXCLUDED.data_scope,
                    tenant_id = EXCLUDED.tenant_id",
            )
            .bind(&row.id)
            .bind(&row.code)
            .bind(&row.name)
            .bind(row.data_scope.as_str())
            .bind(&row.tenant_id)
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
            let rows = if let Some(code) = type_code.as_ref() {
                sqlx::query_as::<
                    _,
                    (
                        String,
                        String,
                        String,
                        serde_json::Value,
                        String,
                        i32,
                        String,
                        Option<String>,
                    ),
                >(
                    "SELECT id, type_code, label, label_i18n, value, sort, data_scope, tenant_id
                     FROM forge_dict_items WHERE type_code = $1
                     ORDER BY sort, label",
                )
                .bind(code)
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?
            } else {
                sqlx::query_as::<
                    _,
                    (
                        String,
                        String,
                        String,
                        serde_json::Value,
                        String,
                        i32,
                        String,
                        Option<String>,
                    ),
                >(
                    "SELECT id, type_code, label, label_i18n, value, sort, data_scope, tenant_id
                     FROM forge_dict_items ORDER BY sort, label",
                )
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?
            };
            Ok(rows
                .into_iter()
                .map(
                    |(id, type_code, label, label_i18n, value, sort, data_scope, tenant_id)| {
                        let label_i18n: BTreeMap<String, String> =
                            serde_json::from_value(label_i18n).unwrap_or_default();
                        DictItemRecord {
                            id,
                            type_code,
                            label,
                            label_i18n,
                            value,
                            sort,
                            data_scope: RoleScope::parse_or_tenant(&data_scope),
                            tenant_id,
                        }
                    },
                )
                .collect())
        })
    }
    fn save_dict_item(&self, row: DictItemRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let label_i18n = serde_json::to_value(&row.label_i18n).unwrap_or_else(|_| json!({}));
            sqlx::query(
                "INSERT INTO forge_dict_items
                    (id, type_code, label, label_i18n, value, sort, data_scope, tenant_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT (id) DO UPDATE SET
                    type_code = EXCLUDED.type_code,
                    label = EXCLUDED.label,
                    label_i18n = EXCLUDED.label_i18n,
                    value = EXCLUDED.value,
                    sort = EXCLUDED.sort,
                    data_scope = EXCLUDED.data_scope,
                    tenant_id = EXCLUDED.tenant_id",
            )
            .bind(&row.id)
            .bind(&row.type_code)
            .bind(&row.label)
            .bind(label_i18n)
            .bind(&row.value)
            .bind(row.sort)
            .bind(row.data_scope.as_str())
            .bind(&row.tenant_id)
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
