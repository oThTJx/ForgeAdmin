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
                "SELECT product_id FROM forge_tenant_product_instances
                 WHERE tenant_id=$1 AND status='active' ORDER BY product_id",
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
                "SELECT tenant_id, product_id FROM forge_tenant_product_instances
                 WHERE status='active' ORDER BY tenant_id, product_id",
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
    fn list_tenant_product_instances(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<TenantProductInstance>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT id, tenant_id, product_id, status, assigned_at_unix_ms,
                        updated_at_unix_ms
                 FROM forge_tenant_product_instances
                 WHERE tenant_id=$1 ORDER BY product_id, id",
            )
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            rows.iter().map(instance_from_row).collect()
        })
    }
    fn get_tenant_product_instance(
        &self,
        tenant_id: String,
        product_id: String,
    ) -> CatalogFuture<'_, Option<TenantProductInstance>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT id, tenant_id, product_id, status, assigned_at_unix_ms,
                        updated_at_unix_ms
                 FROM forge_tenant_product_instances
                 WHERE tenant_id=$1 AND product_id=$2",
            )
            .bind(&tenant_id)
            .bind(&product_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(catalog_db)?;
            row.as_ref().map(instance_from_row).transpose()
        })
    }
    fn get_tenant_product_instance_by_id(
        &self,
        id: String,
    ) -> CatalogFuture<'_, Option<TenantProductInstance>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT id, tenant_id, product_id, status, assigned_at_unix_ms,
                        updated_at_unix_ms
                 FROM forge_tenant_product_instances
                 WHERE id=$1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(catalog_db)?;
            row.as_ref().map(instance_from_row).transpose()
        })
    }
    fn update_tenant_with_products(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
    ) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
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

            reconcile_pg_instances(
                &mut tx,
                &tenant.id,
                &product_ids,
                (forge_auth::unix_now() as i64).saturating_mul(1000),
            )
            .await?;
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }
    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            sqlx::query("DELETE FROM forge_tenant_product_instances WHERE tenant_id=$1")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            sqlx::query("DELETE FROM forge_tenants WHERE id=$1")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }

    fn list_entitlements_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<crate::entitlement::EntitlementSnapshot>> {
        Box::pin(async move {
            use sqlx::Row;
            let rows = sqlx::query(
                "SELECT e.tenant_product_id, e.features, e.quotas, e.trial_ends_at_unix, e.status
                 FROM forge_tenant_entitlements e
                 JOIN forge_tenant_product_instances i
                   ON i.id = e.tenant_product_id
                 WHERE i.tenant_id = $1
                 ORDER BY e.tenant_product_id ASC",
            )
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let features: Vec<String> = serde_json::from_value(row.get("features"))
                    .map_err(|error| error.to_string())?;
                let quotas: std::collections::BTreeMap<String, u64> =
                    serde_json::from_value(row.get("quotas"))
                        .map_err(|error| error.to_string())?;
                out.push(crate::entitlement::EntitlementSnapshot {
                    tenant_product_id: row.get("tenant_product_id"),
                    features: features.into_iter().collect(),
                    quotas,
                    trial_ends_at_unix: row
                        .get::<Option<i64>, _>("trial_ends_at_unix")
                        .map(|value| value as u64),
                    status: match row.get::<String, _>("status").as_str() {
                        "active" => crate::entitlement::EntitlementStatus::Active,
                        "trial" => crate::entitlement::EntitlementStatus::Trial,
                        "suspended" => crate::entitlement::EntitlementStatus::Suspended,
                        _ => crate::entitlement::EntitlementStatus::Expired,
                    },
                });
            }
            Ok(out)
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
            // One transaction: tenant row, products, root department and the
            // bootstrap membership commit together. No role row is issued: a
            // tenant's authority comes from the built-in Owner role and from
            // in-product business roles.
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

            reconcile_pg_instances(
                &mut tx,
                &tenant.id,
                &product_ids,
                (now as i64).saturating_mul(1000),
            )
            .await?;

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
                    // The bootstrap administrator starts with no role and no
                    // grant and stays role-less here: its authority is the
                    // product-derived tenant system role, which the tenant role
                    // sync derives but never attaches — binding it to a
                    // membership is tenant-access wiring.
                    let row = UserTenantMembership {
                        user_id,
                        scope: RoleScope::Tenant,
                        tenant_id: Some(tenant_id.clone()),
                        role_ids: Vec::new(),
                        dept_id: Some(root_dept_id.clone()),
                        permissions: Vec::new(),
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
                root_dept_id,
                bootstrap_membership,
            })
        })
    }
}

fn instance_from_row(row: &sqlx::postgres::PgRow) -> Result<TenantProductInstance, String> {
    let status_raw: String = row.try_get("status").map_err(catalog_db)?;
    Ok(TenantProductInstance {
        id: row.try_get("id").map_err(catalog_db)?,
        tenant_id: row.try_get("tenant_id").map_err(catalog_db)?,
        product_id: row.try_get("product_id").map_err(catalog_db)?,
        status: TenantProductStatus::parse(&status_raw)
            .unwrap_or(TenantProductStatus::Uninstalled),
        assigned_at_unix_ms: row.try_get("assigned_at_unix_ms").map_err(catalog_db)?,
        updated_at_unix_ms: row.try_get("updated_at_unix_ms").map_err(catalog_db)?,
    })
}

async fn reconcile_pg_instances(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: &str,
    product_ids: &[String],
    now_ms: i64,
) -> Result<(), String> {
    let existing = sqlx::query(
        "SELECT product_id FROM forge_tenant_product_instances WHERE tenant_id=$1",
    )
    .bind(tenant_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(catalog_db)?;
    for row in existing {
        let product_id: String = row.get("product_id");
        if !product_ids.iter().any(|id| id == &product_id) {
            sqlx::query(
                "UPDATE forge_tenant_product_instances
                 SET status='uninstalled', updated_at_unix_ms=$3
                 WHERE tenant_id=$1 AND product_id=$2 AND status <> 'uninstalled'",
            )
            .bind(tenant_id)
            .bind(&product_id)
            .bind(now_ms)
            .execute(&mut **tx)
            .await
            .map_err(catalog_db)?;
        }
    }
    for product_id in product_ids {
        let id = tenant_product_instance_id(tenant_id, product_id);
        sqlx::query(
            "INSERT INTO forge_tenant_product_instances
                (id, tenant_id, product_id, status, assigned_at_unix_ms, updated_at_unix_ms)
             VALUES ($1,$2,$3,'active',$4,$4)
             ON CONFLICT (tenant_id, product_id) DO UPDATE SET
                status='active', updated_at_unix_ms=EXCLUDED.updated_at_unix_ms",
        )
        .bind(&id)
        .bind(tenant_id)
        .bind(product_id)
        .bind(now_ms)
        .execute(&mut **tx)
        .await
        .map_err(catalog_db)?;
    }
    Ok(())
}
