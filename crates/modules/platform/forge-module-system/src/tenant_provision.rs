//! Role templates + tenant create provisioning (ADR-031 §3.3 / §5).
//!
//! `forge_role_templates` are platform blueprints. A tenant create clones **no**
//! blueprint: a tenant administrator is a product-derived system role
//! ([`crate::role_product::sync_tenant_system_roles`] runs right after the
//! tenant row is written) and its business roles are operator-authored inside a
//! product — never template copies. The named bootstrap user receives the first
//! tenant membership, which starts with no role ids and is left role-less here:
//! the tenant role sync derives the product system roles, it never attaches one
//! to a membership — that binding is tenant-access wiring.
//! Blueprints are never assignable to a membership, and editing a blueprint never
//! rewrites an existing tenant's roles.

use crate::catalog::{
    CatalogStore, DeptRecord, ProvisionedTenant, RoleTemplateRecord, TenantRecord,
};
use crate::role_model::DataScope;

/// Seeded blueprint ids; stable because tenant role ids derive from them.
pub const TEMPLATE_ADMIN_ID: &str = "tpl-admin";
pub const TEMPLATE_OPERATOR_ID: &str = "tpl-operator";

/// Seed the default platform blueprints (idempotent, repair-only).
///
/// - `tpl-admin` — `builtin` + deployment-wide data scope: the tenant
///   administrator blueprint marker. It materializes no tenant role.
/// - `tpl-operator` — every enabled non-button menu node, `self` data scope: a
///   reusable operator blueprint. No tenant receives a clone of it.
///
/// Seeded rows are only repaired when a *structural* mark is missing (an
/// operator edit of name / grants / remark always wins).
pub async fn ensure_role_templates(catalog: &dyn CatalogStore) -> Result<(), String> {
    let now = forge_auth::unix_now();
    let operator_menus: Vec<String> = {
        let mut ids: Vec<String> = catalog
            .list_menus()
            .await?
            .into_iter()
            .filter(|menu| menu.enabled && menu.menu_type != "button")
            .map(|menu| menu.id)
            .collect();
        ids.sort();
        ids
    };
    let seeds = [
        RoleTemplateRecord {
            id: TEMPLATE_ADMIN_ID.into(),
            name: "Administrator".into(),
            menu_ids: Vec::new(),
            data_scope: DataScope::All,
            dept_ids: Vec::new(),
            builtin: true,
            sort: 0,
            remark: Some("seed".into()),
            created_at: now,
            updated_at: now,
        },
        RoleTemplateRecord {
            id: TEMPLATE_OPERATOR_ID.into(),
            name: "Operator".into(),
            menu_ids: operator_menus,
            data_scope: DataScope::SelfOnly,
            dept_ids: Vec::new(),
            builtin: false,
            sort: 1,
            remark: Some("seed".into()),
            created_at: now,
            updated_at: now,
        },
    ];
    for seed in seeds {
        match catalog.get_role_template(seed.id.clone()).await? {
            None => catalog.save_role_template(seed).await?,
            Some(mut existing) => {
                // Repair structural marks only; timestamps of an untouched row
                // are not rewritten.
                let mut changed = false;
                if existing.builtin != seed.builtin {
                    existing.builtin = seed.builtin;
                    changed = true;
                }
                if existing.created_at == 0 {
                    existing.created_at = seed.created_at;
                    changed = true;
                }
                if existing.updated_at == 0 {
                    existing.updated_at = seed.updated_at;
                    changed = true;
                }
                if changed {
                    catalog.save_role_template(existing).await?;
                }
            }
        }
    }
    Ok(())
}

/// Persist a new tenant and its bootstrap rows.
///
/// Called only from explicit tenant-create paths — never from request-time
/// `ensure_tenant` fallbacks. The backend performs the whole write in one
/// transaction (tenant row, product assignments, root department, bootstrap
/// membership), so no tenant can exist without its structural rows. **No role
/// row is issued**: a tenant's roles come from the product system-role sync and
/// from in-product business roles.
pub async fn provision_new_tenant(
    catalog: &dyn CatalogStore,
    tenant: TenantRecord,
    product_ids: Vec<String>,
    bootstrap_user: Option<String>,
) -> Result<ProvisionedTenant, String> {
    // Seed the platform blueprints first: the create path never depends on a
    // prior boot having written them.
    ensure_role_templates(catalog).await?;
    let tenant_id = tenant.id.clone();
    let provisioned = catalog
        .provision_tenant(tenant, product_ids, bootstrap_user)
        .await?;
    // Root department is created inside the transaction; make sure it exists for
    // backends that only clone roles.
    ensure_tenant_root_dept(catalog, &tenant_id).await?;
    Ok(provisioned)
}

async fn ensure_tenant_root_dept(
    catalog: &dyn CatalogStore,
    tenant_id: &str,
) -> Result<(), String> {
    if catalog
        .get_dept(provisioned_root_dept_id(tenant_id))
        .await?
        .is_some()
    {
        return Ok(());
    }
    catalog
        .save_dept(DeptRecord {
            id: provisioned_root_dept_id(tenant_id),
            parent_id: None,
            name: "Root".into(),
            sort: 0,
            status: "active".into(),
            tenant_id: Some(tenant_id.into()),
        })
        .await?;
    Ok(())
}

/// Root department id of a tenant (`root` for the reserved default tenant).
pub fn provisioned_root_dept_id(tenant_id: &str) -> String {
    if tenant_id == forge_kernel::core::SINGLE_TENANT_ID {
        "root".to_string()
    } else {
        format!("root-{tenant_id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{
        DeptStore, MemoryCatalog, MenuStore, RoleStore, RoleTemplateStore, TenantStatus,
    };

    fn tenant(id: &str) -> TenantRecord {
        TenantRecord {
            id: id.into(),
            name: id.into(),
            status: TenantStatus::Active,
            description: None,
            created_at: 1,
            updated_at: 1,
        }
    }

    #[tokio::test]
    async fn provisioning_issues_no_role_rows() {
        let catalog = MemoryCatalog::new();
        let provisioned =
            provision_new_tenant(&catalog, tenant("t1"), Vec::new(), Some("u1".into()))
                .await
                .unwrap();
        // The blueprints are seeded, but no tenant role is cloned from them: the
        // administrator is the product-derived system role.
        assert_eq!(catalog.list_role_templates().await.unwrap().len(), 2);
        assert!(
            catalog.list_roles("t1".into()).await.unwrap().is_empty(),
            "a tenant create clones no role template"
        );
        let membership = provisioned.bootstrap_membership.expect("tenant admin");
        assert_eq!(membership.tenant_id.as_deref(), Some("t1"));
        assert_eq!(membership.dept_id.as_deref(), Some("root-t1"));
        assert!(membership.role_ids.is_empty());
        assert!(membership.permissions.is_empty());
        // Root department is tenant-owned.
        let root = catalog
            .get_dept(provisioned_root_dept_id("t1"))
            .await
            .unwrap()
            .expect("root dept");
        assert_eq!(root.tenant_id.as_deref(), Some("t1"));
    }

    #[tokio::test]
    async fn blueprint_edit_does_not_rewrite_existing_tenant_roles() {
        let catalog = MemoryCatalog::new();
        catalog
            .save_menu(crate::catalog::MenuRecord {
                id: "system.users".into(),
                title: "Users".into(),
                menu_type: "menu".into(),
                enabled: true,
                ..Default::default()
            })
            .await
            .unwrap();
        provision_new_tenant(&catalog, tenant("t1"), Vec::new(), None)
            .await
            .unwrap();
        // A row still carrying blueprint provenance (the template CRUD surface
        // outlives provisioning) is the operator's: a blueprint edit never
        // rewrites it.
        let legacy = crate::catalog::RoleRecord {
            id: format!("t1-{TEMPLATE_OPERATOR_ID}"),
            tenant_id: Some("t1".into()),
            source_template_id: Some(TEMPLATE_OPERATOR_ID.into()),
            name: "Operator".into(),
            menu_ids: vec!["system.users".into()],
            ..Default::default()
        };
        catalog.save_role(legacy.clone()).await.unwrap();
        let mut template = catalog
            .get_role_template(TEMPLATE_OPERATOR_ID.into())
            .await
            .unwrap()
            .unwrap();
        template.menu_ids = vec!["orders".into()];
        catalog.save_role_template(template).await.unwrap();
        let clone = catalog
            .get_role("t1".into(), legacy.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(clone.menu_ids, legacy.menu_ids, "clone stays independent");
    }

    #[tokio::test]
    async fn provisioning_two_tenants_writes_no_roles() {
        let catalog = MemoryCatalog::new();
        provision_new_tenant(&catalog, tenant("t1"), Vec::new(), None)
            .await
            .unwrap();
        provision_new_tenant(&catalog, tenant("t2"), Vec::new(), None)
            .await
            .unwrap();
        assert!(catalog.list_roles("t1".into()).await.unwrap().is_empty());
        assert!(catalog.list_roles("t2".into()).await.unwrap().is_empty());
        // Re-running provisioning changes nothing either: it issues no roles, so
        // there is nothing to duplicate.
        provision_new_tenant(&catalog, tenant("t1"), Vec::new(), None)
            .await
            .unwrap();
        assert!(catalog.list_roles("t1".into()).await.unwrap().is_empty());
    }
}
