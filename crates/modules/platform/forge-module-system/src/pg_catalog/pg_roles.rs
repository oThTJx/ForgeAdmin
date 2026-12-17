use super::*;
use crate::catalog::*;

impl RoleStore for PgCatalog {
    fn list_roles(&self, tenant_id: String) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles
                 WHERE scope = 'tenant' AND tenant_id = $1 ORDER BY name, id"
            )))
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(role_from_row).collect()
        })
    }
    fn list_platform_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles
                 WHERE scope = 'deployment' ORDER BY name, id"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(role_from_row).collect()
        })
    }
    fn list_all_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles ORDER BY name, id"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(role_from_row).collect()
        })
    }
    fn get_role(&self, tenant_id: String, id: String) -> CatalogFuture<'_, Option<RoleRecord>> {
        Box::pin(async move {
            // The tenant domain and the tenant are part of the key: a role of
            // another tenant (or of the platform domain) is not addressable, so
            // callers cannot probe or edit it.
            let row = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles
                 WHERE id = $1 AND scope = 'tenant' AND tenant_id = $2"
            )))
            .bind(&id)
            .bind(&tenant_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.as_ref().map(role_from_row).transpose()
        })
    }
    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_role_domain(&role)?;
            sqlx::query(
                "INSERT INTO forge_roles
                    (id, scope, tenant_id, product_id, system, name, menu_ids,
                     remark, status, sort, data_scope, dept_ids, created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
                 ON CONFLICT (id) DO UPDATE SET
                    scope = EXCLUDED.scope,
                    tenant_id = EXCLUDED.tenant_id,
                    product_id = EXCLUDED.product_id,
                    system = EXCLUDED.system,
                    name = EXCLUDED.name,
                    menu_ids = EXCLUDED.menu_ids,
                    remark = EXCLUDED.remark,
                    status = EXCLUDED.status,
                    sort = EXCLUDED.sort,
                    data_scope = EXCLUDED.data_scope,
                    dept_ids = EXCLUDED.dept_ids,
                    updated_at = EXCLUDED.updated_at",
            )
            .bind(&role.id)
            .bind(role.scope.as_str())
            .bind(role.tenant_id.clone())
            .bind(&role.product_id)
            .bind(role.system)
            .bind(&role.name)
            .bind(json!(role.menu_ids))
            .bind(&role.remark)
            .bind(role.status.as_str())
            .bind(role.sort)
            .bind(role.data_scope.as_str())
            .bind(json!(role.dept_ids))
            .bind(role.created_at as i64)
            .bind(role.updated_at as i64)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }
    fn delete_platform_role(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_roles WHERE id=$1 AND tenant_id IS NULL")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(catalog_db)?;
            Ok(())
        })
    }

    fn delete_role(&self, tenant_id: String, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "DELETE FROM forge_roles
                 WHERE id = $1 AND scope = 'tenant' AND tenant_id = $2",
            )
            .bind(&id)
            .bind(&tenant_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }
    fn roles_for_menu(&self, tenant_id: String, menu_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query_scalar::<_, String>(
                "SELECT id FROM forge_roles
                 WHERE scope = 'tenant' AND tenant_id = $1 AND menu_ids @> to_jsonb($2::text)
                 ORDER BY id",
            )
            .bind(&tenant_id)
            .bind(&menu_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows)
        })
    }
    fn grant_all_enabled_menus_to_empty_roles(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            // Product-capped maintenance: load empty deployment rows, resolve each
            // ceiling in Rust (same helper as Memory), write `menu_ids` only so
            // timestamps stay untouched.
            let role_rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles
                 WHERE scope = 'deployment' AND jsonb_array_length(menu_ids) = 0"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            if role_rows.is_empty() {
                return Ok(0);
            }
            let roles: Vec<RoleRecord> = role_rows
                .iter()
                .map(role_from_row)
                .collect::<CatalogResult<Vec<_>>>()?;
            let menu_rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {MENU_COLUMNS} FROM forge_menus"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let menus: Vec<MenuRecord> = menu_rows
                .iter()
                .map(menu_from_row)
                .collect::<CatalogResult<Vec<_>>>()?;
            let products = self.list_products().await?;
            let by_product: std::collections::BTreeMap<&str, &crate::product_catalog::Product> =
                products
                    .iter()
                    .map(|product| (product.id.as_str(), product))
                    .collect();
            let mut touched = 0u64;
            for role in &roles {
                let product = role
                    .product_id
                    .as_deref()
                    .and_then(|id| by_product.get(id).copied());
                let Some(menu_ids) =
                    crate::role_product::maintenance_menus_for_empty_deployment_role(
                        role, product, &menus,
                    )
                else {
                    continue;
                };
                let menu_ids = serde_json::to_value(&menu_ids).map_err(|error| error.to_string())?;
                sqlx::query(
                    "UPDATE forge_roles SET menu_ids = $1 WHERE id = $2 AND scope = 'deployment'",
                )
                .bind(menu_ids)
                .bind(&role.id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
                touched += 1;
            }
            Ok(touched)
        })
    }
    fn permissions_for_roles(
        &self,
        tenant_id: String,
        role_ids: Vec<String>,
    ) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            if role_ids.is_empty() {
                return Ok(Vec::new());
            }
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles
                 WHERE id = ANY($1) AND scope = 'tenant' AND tenant_id = $2"
            )))
            .bind(&role_ids)
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let roles: Vec<RoleRecord> = rows
                .iter()
                .map(role_from_row)
                .collect::<CatalogResult<Vec<_>>>()?;
            let mut node_ids: Vec<String> = roles
                .iter()
                .flat_map(|r| r.menu_ids.iter().cloned())
                .collect();
            node_ids.sort();
            node_ids.dedup();
            let menus: Vec<MenuRecord> = if node_ids.is_empty() {
                Vec::new()
            } else {
                let menu_rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                    "SELECT {MENU_COLUMNS} FROM forge_menus WHERE id = ANY($1)"
                )))
                .bind(&node_ids)
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?;
                menu_rows
                    .iter()
                    .map(menu_from_row)
                    .collect::<CatalogResult<Vec<_>>>()?
            };
            Ok(permissions_from_roles(&roles, &menus))
        })
    }
}
