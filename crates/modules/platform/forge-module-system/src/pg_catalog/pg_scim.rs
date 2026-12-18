//! SCIM persistence (W7-5b).

use super::*;
use crate::scim::{plan_scim_user, ScimError, ScimFuture, ScimOutcome, ScimStore, ScimUser};

impl ScimStore for PgCatalog {
    /// Tenant-scoped SCIM upsert. The user id is derived from
    /// `(tenant, external_id)` so a replay cannot mint a second member.
    fn scim_apply<'a>(&'a self, tenant_id: &'a str, payload: &'a ScimUser) -> ScimFuture<'a> {
        Box::pin(async move {
            if tenant_id.trim().is_empty() {
                return Err(ScimError::MissingTenant.as_str().to_string());
            }
            let existing = sqlx::query(
                "SELECT external_id, active FROM forge_scim_users WHERE tenant_id = $1",
            )
            .bind(tenant_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            let existing: Vec<ScimUser> = existing
                .into_iter()
                .map(|row| ScimUser {
                    external_id: row.get("external_id"),
                    user_name: String::new(),
                    email: String::new(),
                    active: row.get("active"),
                })
                .collect();
            let plan =
                plan_scim_user(&existing, payload).map_err(|error| error.as_str().to_string())?;
            let user_id = format!("scim:{tenant_id}:{}", payload.external_id);
            sqlx::query(
                "INSERT INTO forge_scim_users
                (tenant_id, external_id, user_id, active, user_name, email, updated_at_unix)
             VALUES ($1,$2,$3,$4,$5,$6,$7)
             ON CONFLICT (tenant_id, external_id) DO UPDATE SET
                active = EXCLUDED.active,
                user_name = EXCLUDED.user_name,
                email = EXCLUDED.email,
                updated_at_unix = EXCLUDED.updated_at_unix",
            )
            .bind(tenant_id)
            .bind(&payload.external_id)
            .bind(&user_id)
            .bind(payload.active)
            .bind(&payload.user_name)
            .bind(&payload.email)
            .bind(crate::catalog::now_unix_secs() as i64)
            .execute(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(ScimOutcome {
                action: plan.action,
                user_id,
                revoke_sessions: plan.must_revoke_sessions,
            })
        })
    }
}
