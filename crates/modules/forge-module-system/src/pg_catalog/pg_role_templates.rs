use crate::catalog::*;
use super::*;

impl RoleTemplateStore for PgCatalog {
    fn list_role_templates(&self) -> CatalogFuture<'_, Vec<RoleTemplateRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_TEMPLATE_COLUMNS} FROM forge_role_templates ORDER BY sort, name, id"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(role_template_from_row).collect()
        })
    }
    fn get_role_template(
        &self,
        id: String,
    ) -> CatalogFuture<'_, Option<RoleTemplateRecord>> {
        Box::pin(async move {
            let row = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_TEMPLATE_COLUMNS} FROM forge_role_templates WHERE id = $1"
            )))
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.as_ref().map(role_template_from_row).transpose()
        })
    }
    fn save_role_template(&self, template: RoleTemplateRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_role_templates
                    (id, name, menu_ids, data_scope, dept_ids, builtin, sort, remark,
                     created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    menu_ids = EXCLUDED.menu_ids,
                    data_scope = EXCLUDED.data_scope,
                    dept_ids = EXCLUDED.dept_ids,
                    builtin = EXCLUDED.builtin,
                    sort = EXCLUDED.sort,
                    remark = EXCLUDED.remark,
                    updated_at = EXCLUDED.updated_at",
            )
            .bind(&template.id)
            .bind(&template.name)
            .bind(json!(template.menu_ids))
            .bind(template.data_scope.as_str())
            .bind(json!(template.dept_ids))
            .bind(template.builtin)
            .bind(template.sort)
            .bind(&template.remark)
            .bind(template.created_at as i64)
            .bind(template.updated_at as i64)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }
    fn delete_role_template(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_role_templates WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            Ok(())
        })
    }
}
