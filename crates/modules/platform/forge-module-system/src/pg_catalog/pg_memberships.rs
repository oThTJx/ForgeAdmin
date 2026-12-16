use super::{map, PgCatalog, MEMBERSHIP_COLUMNS};
use crate::catalog::{
    validate_membership_domain, CatalogFuture, MembershipStatus, MembershipStore, RoleScope,
    UserTenantMembership,
};
use serde_json::{json, Value as JsonValue};
use sqlx::{AssertSqlSafe, Row};

impl MembershipStore for PgCatalog {
    fn list_memberships_for_user(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let rows = sqlx::query(AssertSqlSafe(format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM forge_user_tenants
                 WHERE user_id = $1 ORDER BY scope, tenant_id"
            )))
            .bind(&user_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(row_to_membership(&row)?);
            }
            Ok(out)
        })
    }

    fn get_membership(
        &self,
        user_id: String,
        tenant_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>> {
        Box::pin(async move {
            let row = sqlx::query(AssertSqlSafe(format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM forge_user_tenants
                 WHERE user_id = $1 AND scope = 'tenant' AND tenant_id = $2"
            )))
            .bind(&user_id)
            .bind(&tenant_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.map(|r| row_to_membership(&r)).transpose()
        })
    }

    fn get_platform_membership(
        &self,
        user_id: String,
    ) -> CatalogFuture<'_, Option<UserTenantMembership>> {
        Box::pin(async move {
            let row = sqlx::query(AssertSqlSafe(format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM forge_user_tenants
                 WHERE user_id = $1 AND scope = 'deployment'"
            )))
            .bind(&user_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.map(|r| row_to_membership(&r)).transpose()
        })
    }

    fn save_membership(&self, row: UserTenantMembership) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_membership_domain(&row)?;
            let role_ids = serde_json::to_value(&row.role_ids).unwrap_or_else(|_| json!([]));
            let permissions = serde_json::to_value(&row.permissions).unwrap_or_else(|_| json!([]));
            sqlx::query(
                "INSERT INTO forge_user_tenants
                    (user_id, scope, tenant_id, role_ids, dept_id, permissions, status,
                     created_at_unix_ms)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                 ON CONFLICT (user_id, scope, tenant_id) DO UPDATE SET
                    role_ids = EXCLUDED.role_ids,
                    dept_id = EXCLUDED.dept_id,
                    permissions = EXCLUDED.permissions,
                    status = EXCLUDED.status",
            )
            .bind(&row.user_id)
            .bind(row.scope.as_str())
            .bind(row.tenant_id.clone())
            .bind(role_ids)
            .bind(&row.dept_id)
            .bind(permissions)
            .bind(row.status.as_str())
            .bind(row.created_at_unix_ms)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn delete_membership(&self, user_id: String, tenant_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "DELETE FROM forge_user_tenants
                 WHERE user_id = $1 AND scope = 'tenant' AND tenant_id = $2",
            )
            .bind(&user_id)
            .bind(&tenant_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn delete_platform_membership(&self, user_id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "DELETE FROM forge_user_tenants WHERE user_id = $1 AND scope = 'deployment'",
            )
            .bind(&user_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn list_memberships_for_tenant(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let rows = sqlx::query(AssertSqlSafe(format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM forge_user_tenants
                 WHERE scope = 'tenant' AND tenant_id = $1 ORDER BY user_id"
            )))
            .bind(&tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(row_to_membership(&row)?);
            }
            Ok(out)
        })
    }

    fn list_platform_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let rows = sqlx::query(AssertSqlSafe(format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM forge_user_tenants
                 WHERE scope = 'deployment' ORDER BY user_id"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(row_to_membership(&row)?);
            }
            Ok(out)
        })
    }

    fn list_all_memberships(&self) -> CatalogFuture<'_, Vec<UserTenantMembership>> {
        Box::pin(async move {
            let rows = sqlx::query(AssertSqlSafe(format!(
                "SELECT {MEMBERSHIP_COLUMNS} FROM forge_user_tenants ORDER BY user_id, scope, tenant_id"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(row_to_membership(&row)?);
            }
            Ok(out)
        })
    }
}

fn row_to_membership(row: &sqlx::postgres::PgRow) -> Result<UserTenantMembership, String> {
    let role_ids: JsonValue = row.try_get("role_ids").map_err(map)?;
    let permissions: JsonValue = row.try_get("permissions").map_err(map)?;
    let status_raw: String = row.try_get("status").map_err(map)?;
    let domain_raw: String = row.try_get("scope").map_err(map)?;
    Ok(UserTenantMembership {
        user_id: row.try_get("user_id").map_err(map)?,
        scope: RoleScope::parse_or_tenant(&domain_raw),
        tenant_id: row.try_get("tenant_id").map_err(map)?,
        role_ids: serde_json::from_value(role_ids).unwrap_or_default(),
        dept_id: row.try_get("dept_id").map_err(map)?,
        permissions: serde_json::from_value(permissions).unwrap_or_default(),
        status: MembershipStatus::parse(&status_raw).unwrap_or(MembershipStatus::Disabled),
        created_at_unix_ms: row.try_get("created_at_unix_ms").map_err(map)?,
    })
}
