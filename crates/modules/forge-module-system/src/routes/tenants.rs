//! Tenant registry: platform-operator CRUD for deployment tenants.

use super::{require_perm, SharedCatalog, SharedInvalidation, SharedUsers};
use crate::catalog::{TenantRecord, TenantStatus};
use axum::extract::{Path, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_kernel::core::{permissions_grant, validate_tenant_id, SINGLE_TENANT_ID};
use forge_web_axum::WebError;
use serde_json::{json, Value};
use std::collections::HashMap;

fn require_console_admin(user: &CurrentUser) -> Result<(), WebError> {
    if permissions_grant(user.user.permissions.iter().map(String::as_str), "*") {
        Ok(())
    } else {
        Err(WebError::Forbidden("platform_admin_required".into()))
    }
}

fn validate_shape(tenant: &TenantRecord) -> Result<(), WebError> {
    if tenant.name.trim().is_empty() {
        return Err(WebError::BadRequest("tenant.name.required".into()));
    }
    if tenant.name.chars().count() > 128 {
        return Err(WebError::BadRequest("tenant.name.too_long".into()));
    }
    if tenant
        .description
        .as_deref()
        .is_some_and(|value| value.chars().count() > 500)
    {
        return Err(WebError::BadRequest("tenant.description.too_long".into()));
    }
    Ok(())
}

fn now_unix() -> u64 {
    forge_auth::unix_now()
}

pub(super) async fn list_tenants(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.access")?;
    require_console_admin(&user)?;
    let tenants = catalog.list_tenants().await.map_err(WebError::Internal)?;
    let mut user_counts: HashMap<String, u64> = HashMap::new();
    for account in users.list().await.map_err(WebError::from)? {
        if let Some(tenant) = account.attrs.get("tenant") {
            *user_counts.entry(tenant.to_string()).or_default() += 1;
        }
    }
    let mut dept_counts: HashMap<String, u64> = HashMap::new();
    for dept in catalog.list_depts().await.map_err(WebError::Internal)? {
        if let Some(tenant) = dept.tenant_id {
            *dept_counts.entry(tenant).or_default() += 1;
        }
    }
    let data: Vec<Value> = tenants
        .into_iter()
        .map(|tenant| {
            let users = user_counts.get(&tenant.id).copied().unwrap_or(0);
            let depts = dept_counts.get(&tenant.id).copied().unwrap_or(0);
            json!({
                "id": tenant.id,
                "name": tenant.name,
                "status": tenant.status.as_str(),
                "description": tenant.description,
                "created_at": tenant.created_at,
                "updated_at": tenant.updated_at,
                "user_count": users,
                "dept_count": depts,
            })
        })
        .collect();
    let total = data.len() as u64;
    Ok(Json(json!({ "data": data, "total": total })))
}

pub(super) async fn create_tenant(
    user: CurrentUser,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    Json(mut tenant): Json<TenantRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.create")?;
    require_console_admin(&user)?;
    tenant.id = validate_tenant_id(tenant.id.trim())
        .map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    if catalog
        .get_tenant(tenant.id.clone())
        .await
        .map_err(WebError::Internal)?
        .is_some()
    {
        return Err(WebError::Conflict("tenant already exists".into()));
    }
    let now = now_unix();
    tenant.created_at = now;
    tenant.updated_at = now;
    catalog
        .save_tenant(tenant.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&tenant.id),
        "create",
        None,
        serde_json::to_value(&tenant).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": tenant })))
}

pub(super) async fn update_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    Json(mut tenant): Json<TenantRecord>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.update")?;
    require_console_admin(&user)?;
    let id =
        validate_tenant_id(id.trim()).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    let before = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    tenant.id = id;
    tenant.name = tenant.name.trim().to_string();
    tenant.description = tenant.description.map(|value| value.trim().to_string());
    validate_shape(&tenant)?;
    if tenant.status == TenantStatus::Disabled && tenant.id == SINGLE_TENANT_ID {
        return Err(WebError::BadRequest("tenant.default_immutable".into()));
    }
    tenant.created_at = before.created_at;
    tenant.updated_at = now_unix();
    catalog
        .save_tenant(tenant.clone())
        .await
        .map_err(WebError::Internal)?;
    if before.status != TenantStatus::Disabled && tenant.status == TenantStatus::Disabled {
        for account in users.list().await.map_err(WebError::from)? {
            if account.attrs.get("tenant") == Some(tenant.id.as_str())
                && !permissions_grant(account.permissions.iter().map(String::as_str), "*")
            {
                let _ = inv.revoke_user_sessions(&account.id).await;
            }
        }
    }
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&tenant.id),
        "update",
        serde_json::to_value(&before).ok(),
        serde_json::to_value(&tenant).ok(),
    )
    .await?;
    Ok(Json(json!({ "data": tenant })))
}

pub(super) async fn delete_tenant(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(audit): State<SharedAudit>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, "system.tenant.delete")?;
    require_console_admin(&user)?;
    let id =
        validate_tenant_id(id.trim()).map_err(|_| WebError::BadRequest("tenant_invalid".into()))?;
    if id == SINGLE_TENANT_ID {
        return Err(WebError::BadRequest("tenant.default_immutable".into()));
    }
    let before = catalog
        .get_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?
        .ok_or(WebError::NotFound)?;
    if users
        .list()
        .await
        .map_err(WebError::from)?
        .iter()
        .any(|account| account.attrs.get("tenant") == Some(id.as_str()))
    {
        return Err(WebError::Conflict("tenant has users".into()));
    }
    if catalog
        .list_depts()
        .await
        .map_err(WebError::Internal)?
        .iter()
        .any(|dept| dept.tenant_id.as_deref() == Some(id.as_str()))
    {
        return Err(WebError::Conflict("tenant has departments".into()));
    }
    catalog
        .delete_tenant(id.clone())
        .await
        .map_err(WebError::Internal)?;
    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.tenants",
        Some(&id),
        "delete",
        serde_json::to_value(&before).ok(),
        None,
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::MemoryCatalog;
    use crate::routes::{SharedCatalog, SharedInvalidation, SharedUsers};
    use axum::extract::State;
    use forge_admin_runtime::MemoryAuditLog;
    use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    #[derive(Default)]
    struct CountingInv;
    impl forge_kernel::core::SessionInvalidation for CountingInv {
        fn revoke_user_sessions<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + 'a>>
        {
            Box::pin(async move { Ok(()) })
        }

        fn bump_perm_version<'a>(
            &'a self,
            _user_id: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<u64, String>> + Send + 'a>>
        {
            Box::pin(async move { Ok(1) })
        }
    }

    fn admin() -> CurrentUser {
        let attrs = AttrMap::new().set("tenant", "default");
        CurrentUser {
            session_id: "s1".into(),
            user: UserAccount {
                id: "root".into(),
                username: "root".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: attrs.clone(),
                allowed_entries: vec![],
                locale: "en-US".into(),
            },
            identity: Identity {
                user_id: Some("root".into()),
                entry: None,
                attrs,
                perm_version: 1,
            },
        }
    }

    fn tenant(id: &str) -> TenantRecord {
        TenantRecord {
            id: id.into(),
            name: format!("Tenant {id}"),
            status: TenantStatus::Active,
            description: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[tokio::test]
    async fn tenant_registry_lifecycle_and_guards() {
        let catalog: SharedCatalog = MemoryCatalog::shared();
        let users: SharedUsers = Arc::new(MemoryUserDirectory::new());
        let inv: SharedInvalidation = Arc::new(CountingInv);
        let audit: SharedAudit = Arc::new(MemoryAuditLog::new());

        let created = create_tenant(
            admin(),
            State(catalog.clone()),
            State(audit.clone()),
            Json(tenant("tenant-c")),
        )
        .await
        .unwrap();
        assert_eq!(created.0["data"]["id"], "tenant-c");

        let listed = list_tenants(admin(), State(catalog.clone()), State(users.clone()))
            .await
            .unwrap();
        assert_eq!(listed.0["total"], 1);

        let mut disabled = tenant("tenant-c");
        disabled.status = TenantStatus::Disabled;
        let updated = update_tenant(
            admin(),
            Path("tenant-c".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone()),
            State(audit.clone()),
            Json(disabled),
        )
        .await
        .unwrap();
        assert_eq!(updated.0["data"]["status"], "disabled");

        users
            .save(UserAccount {
                id: "u1".into(),
                username: "u1".into(),
                password: String::new(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new().set("tenant", "tenant-c"),
                allowed_entries: vec![],
                locale: "en-US".into(),
            })
            .await
            .unwrap();
        let err = delete_tenant(
            admin(),
            Path("tenant-c".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(audit.clone()),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:?}").contains("tenant has users"), "{err:?}");

        let _ = create_tenant(
            admin(),
            State(catalog.clone()),
            State(audit.clone()),
            Json(tenant("tenant-d")),
        )
        .await
        .unwrap();
        let _ = delete_tenant(
            admin(),
            Path("tenant-d".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(audit.clone()),
        )
        .await
        .unwrap();

        assert!(create_tenant(
            admin(),
            State(catalog.clone()),
            State(audit.clone()),
            Json(tenant("Bad/Tenant")),
        )
        .await
        .is_err());
        assert!(delete_tenant(
            admin(),
            Path("default".into()),
            State(catalog),
            State(users),
            State(audit),
        )
        .await
        .is_err());
    }
}
