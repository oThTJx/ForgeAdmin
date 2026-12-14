use crate::catalog::*;
use super::*;

impl RoleStore for PgCatalog {
    fn list_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles ORDER BY name"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(role_from_row).collect()
        })
    }
    fn get_role(&self, id: String) -> CatalogFuture<'_, Option<RoleRecord>> {
        Box::pin(async move {
            let row = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles WHERE id = $1"
            )))
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.as_ref().map(role_from_row).transpose()
        })
    }
    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_roles
                    (id, name, menu_ids, remark, status, sort, data_scope, dept_ids, builtin,
                     created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    menu_ids = EXCLUDED.menu_ids,
                    remark = EXCLUDED.remark,
                    status = EXCLUDED.status,
                    sort = EXCLUDED.sort,
                    data_scope = EXCLUDED.data_scope,
                    dept_ids = EXCLUDED.dept_ids,
                    builtin = EXCLUDED.builtin,
                    updated_at = EXCLUDED.updated_at",
            )
            .bind(&role.id)
            .bind(&role.name)
            .bind(json!(role.menu_ids))
            .bind(&role.remark)
            .bind(role.status.as_str())
            .bind(role.sort)
            .bind(role.data_scope.as_str())
            .bind(json!(role.dept_ids))
            .bind(role.builtin)
            .bind(role.created_at as i64)
            .bind(role.updated_at as i64)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }
    fn delete_role(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_roles WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            Ok(())
        })
    }
    fn roles_for_menu(&self, menu_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query_scalar::<_, String>(
                "SELECT id FROM forge_roles WHERE menu_ids @> to_jsonb($1::text) ORDER BY id",
            )
            .bind(&menu_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows)
        })
    }
    fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            // Maintenance write: grants only, not an operator edit, so timestamps`r`n            // stay untouched.
            let result = sqlx::query(
                r#"
                WITH enabled AS (
                  SELECT COALESCE(jsonb_agg(id ORDER BY sort, id), '[]'::jsonb) AS ids
                  FROM forge_menus WHERE enabled = TRUE AND menu_type <> 'button'
                )
                UPDATE forge_roles r
                SET menu_ids = enabled.ids
                FROM enabled
                WHERE jsonb_array_length(r.menu_ids) = 0
                  AND r.builtin = FALSE
                "#,
            )
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(result.rows_affected())
        })
    }
    fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            if role_ids.is_empty() {
                return Ok(Vec::new());
            }
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles WHERE id = ANY($1)"
            )))
            .bind(&role_ids)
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
