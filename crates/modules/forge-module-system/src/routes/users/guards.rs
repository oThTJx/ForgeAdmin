use super::*;

pub(crate) async fn retains_super_admin(
    catalog: &dyn crate::catalog::CatalogStore,
    role_ids: &[String],
    permissions: &[String],
) -> Result<bool, WebError> {
    if role_ids.is_empty() {
        return Ok(false);
    }
    let builtin = crate::authz_sync::builtin_role_ids(catalog)
        .await
        .map_err(WebError::Internal)?;
    Ok(role_ids.iter().any(|id| builtin.contains(id))
        && forge_kernel::core::permissions_grant(permissions.iter().map(String::as_str), "*"))
}

pub(crate) async fn sync_dept_scope(
    attrs: &mut forge_kernel::core::AttrMap,
    catalog: &dyn crate::catalog::CatalogStore,
    dept_id: Option<&str>,
) -> Result<(), WebError> {
    use crate::dept_scope::{encode, subtree_ids, DEPT_ATTR, DEPT_SCOPE_ATTR};
    let Some(dept) = dept_id else {
        attrs.remove(DEPT_ATTR);
        attrs.remove(DEPT_SCOPE_ATTR);
        return Ok(());
    };
    let depts = catalog.list_depts().await.map_err(WebError::Internal)?;
    attrs.insert(DEPT_ATTR, dept);
    attrs.insert(DEPT_SCOPE_ATTR, encode(&subtree_ids(&depts, dept)));
    Ok(())
}

pub(crate) async fn validate_dept_tenant(
    tenant: Option<&str>,
    catalog: &dyn crate::catalog::CatalogStore,
    dept_id: Option<&str>,
) -> Result<(), WebError> {
    let (Some(tenant), Some(dept_id)) = (tenant, dept_id) else {
        return Ok(());
    };
    let dept = catalog
        .get_dept(dept_id.to_string())
        .await
        .map_err(WebError::Internal)?;
    match dept {
        Some(dept) if dept.tenant_id.as_deref() == Some(tenant) => Ok(()),
        _ => Err(WebError::NotFound),
    }
}
