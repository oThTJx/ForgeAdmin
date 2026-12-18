//! Built-in tenant Owner role (design 2026-12-17 §4.1 / §5.3).

use crate::catalog::{CatalogStore, RoleRecord, RoleScope};
use crate::role_model::{DataScope, RoleStatus};

/// Stable Owner role id: `owner` for the reserved default tenant, namespaced
/// per tenant elsewhere (role ids are globally unique primary keys).
pub fn owner_role_id(tenant_id: &str) -> String {
    if tenant_id == "default" {
        "owner".to_string()
    } else {
        format!("owner:{tenant_id}")
    }
}

pub fn is_owner_role_id(tenant_id: &str, role_id: &str) -> bool {
    role_id == owner_role_id(tenant_id)
}

/// Ensure the tenant's built-in Owner role exists (empty menu row: effective
/// menus are computed at runtime from the current shell ceiling).
pub async fn ensure_owner_role(
    catalog: &dyn CatalogStore,
    tenant_id: &str,
) -> Result<RoleRecord, String> {
    let id = owner_role_id(tenant_id);
    if let Some(existing) = catalog.get_role(tenant_id.to_string(), id.clone()).await? {
        return Ok(existing);
    }
    let now = forge_auth::unix_now();
    let role = RoleRecord {
        id,
        scope: RoleScope::Tenant,
        tenant_id: Some(tenant_id.to_string()),
        system: true,
        name: "Owner".into(),
        menu_ids: Vec::new(),
        permission_codes: Vec::new(),
        remark: Some("built-in tenant Owner".into()),
        data_scope: DataScope::All,
        dept_ids: Vec::new(),
        status: RoleStatus::Active,
        sort: 0,
        created_at: now,
        updated_at: now,
    };
    catalog.save_role(role.clone()).await?;
    Ok(role)
}
