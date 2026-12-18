use super::*;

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
        Some(dept)
            if dept.data_scope == crate::catalog::RoleScope::Tenant
                && dept.tenant_id.as_deref() == Some(tenant) =>
        {
            Ok(())
        }
        _ => Err(WebError::NotFound),
    }
}
