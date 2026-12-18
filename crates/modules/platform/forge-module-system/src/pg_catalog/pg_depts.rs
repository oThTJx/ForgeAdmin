use super::*;
use crate::catalog::*;

impl DeptStore for PgCatalog {
    fn remove_dept_from_roles(&self, dept_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            // `WITH ORDINALITY` + `ORDER BY ord` keeps the surviving dept ids in
            // their stored order, matching the in-memory implementation (a plain
            // `jsonb_agg` would return them in scan order).
            let rows = sqlx::query_scalar::<_, String>(
                "UPDATE forge_roles
                 SET dept_ids = COALESCE((
                       SELECT jsonb_agg(elem ORDER BY ord)
                       FROM jsonb_array_elements_text(dept_ids) WITH ORDINALITY AS t(elem, ord)
                       WHERE elem <> $1
                     ), '[]'::jsonb),
                     updated_at = EXTRACT(EPOCH FROM NOW())::BIGINT
                 WHERE dept_ids @> to_jsonb($1::text)
                 RETURNING id",
            )
            .bind(&dept_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut ids = rows;
            ids.sort();
            Ok(ids)
        })
    }
    fn list_depts(&self) -> CatalogFuture<'_, Vec<DeptRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    Option<String>,
                    String,
                    i32,
                    String,
                    String,
                    Option<String>,
                ),
            >(
                "SELECT id, parent_id, name, sort, status, data_scope, tenant_id
                 FROM forge_depts ORDER BY sort, name",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(
                    |(id, parent_id, name, sort, status, data_scope, tenant_id)| DeptRecord {
                        id,
                        parent_id,
                        name,
                        sort,
                        status,
                        data_scope: RoleScope::parse_or_tenant(&data_scope),
                        tenant_id,
                    },
                )
                .collect())
        })
    }
    fn get_dept(&self, id: String) -> CatalogFuture<'_, Option<DeptRecord>> {
        Box::pin(async move {
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    Option<String>,
                    String,
                    i32,
                    String,
                    String,
                    Option<String>,
                ),
            >(
                "SELECT id, parent_id, name, sort, status, data_scope, tenant_id
                 FROM forge_depts WHERE id = $1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            Ok(row.map(
                |(id, parent_id, name, sort, status, data_scope, tenant_id)| DeptRecord {
                    id,
                    parent_id,
                    name,
                    sort,
                    status,
                    data_scope: RoleScope::parse_or_tenant(&data_scope),
                    tenant_id,
                },
            ))
        })
    }
    fn save_dept(&self, dept: DeptRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_depts (id, parent_id, name, sort, status, data_scope, tenant_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)
                 ON CONFLICT (id) DO UPDATE SET
                    parent_id = EXCLUDED.parent_id,
                    name = EXCLUDED.name,
                    sort = EXCLUDED.sort,
                    status = EXCLUDED.status,
                    data_scope = EXCLUDED.data_scope,
                    tenant_id = EXCLUDED.tenant_id",
            )
            .bind(&dept.id)
            .bind(&dept.parent_id)
            .bind(&dept.name)
            .bind(dept.sort)
            .bind(&dept.status)
            .bind(dept.data_scope.as_str())
            .bind(&dept.tenant_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }
    fn delete_dept(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_depts WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            Ok(())
        })
    }
}
