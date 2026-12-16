use super::*;
use crate::catalog::*;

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
    fn list_tenant_products(&self, tenant_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT product_id FROM forge_tenant_products WHERE tenant_id=$1 ORDER BY product_id",
            )
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(rows.iter().map(|row| row.get("product_id")).collect())
        })
    }
    fn list_all_tenant_products(&self) -> CatalogFuture<'_, Vec<(String, String)>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT tenant_id, product_id FROM forge_tenant_products
                 ORDER BY tenant_id, product_id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(rows
                .iter()
                .map(|row| (row.get("tenant_id"), row.get("product_id")))
                .collect())
        })
    }
    fn update_tenant_with_products(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
        entitled_apps: Vec<String>,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let entitled: std::collections::BTreeSet<String> =
                entitled_apps.into_iter().collect();
            let mut tx = self.db.pool().begin().await.map_err(map)?;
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
            .execute(&mut *tx)
            .await
            .map_err(map)?;

            sqlx::query("DELETE FROM forge_tenant_products WHERE tenant_id=$1")
                .bind(&tenant.id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            for product_id in &product_ids {
                sqlx::query(
                    "INSERT INTO forge_tenant_products (tenant_id, product_id, assigned_at)
                     VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
                )
                .bind(&tenant.id)
                .bind(product_id)
                .bind(forge_auth::unix_now() as i64)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            }

            let rows = sqlx::query(
                "SELECT user_id, app_key, tenant_id, created_at_unix_ms
                 FROM forge_user_apps
                 WHERE scope='tenant' AND tenant_id=$1",
            )
            .bind(&tenant.id)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
            let mut removed = Vec::new();
            for row in rows {
                let app_key: String = row.get("app_key");
                if entitled.contains(&app_key) {
                    continue;
                }
                let user_id: String = row.get("user_id");
                sqlx::query(
                    "DELETE FROM forge_user_apps
                     WHERE scope='tenant' AND tenant_id=$1 AND user_id=$2 AND app_key=$3",
                )
                .bind(&tenant.id)
                .bind(&user_id)
                .bind(&app_key)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
                removed.push(AppGrantRecord {
                    user_id,
                    app_key,
                    scope: AppGrantScope::Tenant,
                    tenant_id: Some(tenant.id.clone()),
                    created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
                });
            }
            tx.commit().await.map_err(map)?;
            Ok(removed)
        })
    }
    fn prune_tenant_grants(
        &self,
        tenant_id: String,
        entitled_apps: Vec<String>,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let entitled: std::collections::BTreeSet<String> =
                entitled_apps.into_iter().collect();
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            let rows = sqlx::query(
                "SELECT user_id, app_key, created_at_unix_ms
                 FROM forge_user_apps WHERE scope='tenant' AND tenant_id=$1",
            )
            .bind(&tenant_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
            let mut removed = Vec::new();
            for row in rows {
                let app_key: String = row.get("app_key");
                if entitled.contains(&app_key) {
                    continue;
                }
                let user_id: String = row.get("user_id");
                sqlx::query(
                    "DELETE FROM forge_user_apps
                     WHERE scope='tenant' AND tenant_id=$1 AND user_id=$2 AND app_key=$3",
                )
                .bind(&tenant_id)
                .bind(&user_id)
                .bind(&app_key)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
                removed.push(AppGrantRecord {
                    user_id,
                    app_key,
                    scope: AppGrantScope::Tenant,
                    tenant_id: Some(tenant_id.clone()),
                    created_at_unix_ms: row.get::<i64, _>("created_at_unix_ms") as u64,
                });
            }
            tx.commit().await.map_err(map)?;
            Ok(removed)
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

    fn provision_tenant(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
        bootstrap_user: Option<String>,
    ) -> CatalogFuture<'_, ProvisionedTenant> {
        Box::pin(async move {
            let tenant_id = tenant.id.clone();
            let now = forge_auth::unix_now();
            // One transaction: tenant row, products, role clones, root department
            // and the bootstrap membership commit together.
            let mut tx = self.db.pool().begin().await.map_err(map)?;

            sqlx::query(
                "INSERT INTO forge_tenants
                    (id, name, status, description, created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    status = EXCLUDED.status,
                    description = EXCLUDED.description,
                    updated_at = EXCLUDED.updated_at",
            )
            .bind(&tenant.id)
            .bind(&tenant.name)
            .bind(tenant.status.as_str())
            .bind(&tenant.description)
            .bind(tenant.created_at as i64)
            .bind(tenant.updated_at as i64)
            .execute(&mut *tx)
            .await
            .map_err(map)?;

            sqlx::query("DELETE FROM forge_tenant_products WHERE tenant_id=$1")
                .bind(&tenant.id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            for product_id in &product_ids {
                sqlx::query(
                    "INSERT INTO forge_tenant_products (tenant_id, product_id, assigned_at)
                     VALUES ($1,$2,$3) ON CONFLICT DO NOTHING",
                )
                .bind(&tenant.id)
                .bind(product_id)
                .bind(now as i64)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            }

            let template_rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_TEMPLATE_COLUMNS} FROM forge_role_templates ORDER BY sort, id"
            )))
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
            let templates: Vec<RoleTemplateRecord> = template_rows
                .iter()
                .map(role_template_from_row)
                .collect::<CatalogResult<Vec<_>>>()?;

            let mut roles = Vec::with_capacity(templates.len());
            for template in &templates {
                let role = template.clone_into_role(&tenant_id, now);
                sqlx::query(
                    "INSERT INTO forge_roles
                        (id, scope, tenant_id, source_template_id, product_id, system, name,
                         menu_ids, remark, status, sort, data_scope, dept_ids, builtin,
                         created_at, updated_at)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)
                     ON CONFLICT (id) DO NOTHING",
                )
                .bind(&role.id)
                .bind(role.scope.as_str())
                .bind(role.tenant_id.clone())
                .bind(&role.source_template_id)
                .bind(&role.product_id)
                .bind(role.system)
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
                .execute(&mut *tx)
                .await
                .map_err(map)?;
                roles.push(role);
            }

            let root_dept_id = if tenant_id == forge_kernel::core::SINGLE_TENANT_ID {
                "root".to_string()
            } else {
                format!("root-{tenant_id}")
            };
            sqlx::query(
                "INSERT INTO forge_depts (id, parent_id, name, sort, status, tenant_id)
                 VALUES ($1, NULL, 'Root', 0, 'active', $2)
                 ON CONFLICT (id) DO NOTHING",
            )
            .bind(&root_dept_id)
            .bind(&tenant_id)
            .execute(&mut *tx)
            .await
            .map_err(map)?;

            let bootstrap_membership = match bootstrap_user {
                None => None,
                Some(user_id) => {
                    let mut role_ids: Vec<String> = roles
                        .iter()
                        .filter(|role| role.builtin)
                        .map(|role| role.id.clone())
                        .collect();
                    if role_ids.is_empty() {
                        role_ids = roles.iter().map(|role| role.id.clone()).collect();
                    }
                    let menu_rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                        "SELECT {MENU_COLUMNS} FROM forge_menus"
                    )))
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(map)?;
                    let menus: Vec<MenuRecord> = menu_rows
                        .iter()
                        .map(menu_from_row)
                        .collect::<CatalogResult<Vec<_>>>()?;
                    let granted: Vec<RoleRecord> = roles
                        .iter()
                        .filter(|role| role_ids.contains(&role.id))
                        .cloned()
                        .collect();
                    let permissions = permissions_from_roles(&granted, &menus);
                    let row = UserTenantMembership {
                        user_id,
                        scope: RoleScope::Tenant,
                        tenant_id: Some(tenant_id.clone()),
                        role_ids,
                        dept_id: Some(root_dept_id.clone()),
                        permissions,
                        status: MembershipStatus::Active,
                        created_at_unix_ms: (now as i64).saturating_mul(1000),
                    };
                    sqlx::query(
                        "INSERT INTO forge_user_tenants
                            (user_id, scope, tenant_id, role_ids, dept_id, permissions, status,
                             created_at_unix_ms)
                         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                         ON CONFLICT (user_id, scope, tenant_id) DO NOTHING",
                    )
                    .bind(&row.user_id)
                    .bind(row.scope.as_str())
                    .bind(row.tenant_id.clone())
                    .bind(json!(row.role_ids))
                    .bind(&row.dept_id)
                    .bind(json!(row.permissions))
                    .bind(row.status.as_str())
                    .bind(row.created_at_unix_ms)
                    .execute(&mut *tx)
                    .await
                    .map_err(map)?;
                    Some(row)
                }
            };

            tx.commit().await.map_err(map)?;
            Ok(ProvisionedTenant {
                tenant,
                roles,
                root_dept_id,
                bootstrap_membership,
            })
        })
    }
}
