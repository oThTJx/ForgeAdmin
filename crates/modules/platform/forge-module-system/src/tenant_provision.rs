//! Role templates + tenant create provisioning (ADR-031 §3.3 / §5).
//!
//! `forge_role_templates` are platform blueprints. A tenant is only created
//! together with its **role clones** (one `forge_roles` row per non-builtin
//! blueprint, carrying `source_template_id`). A `builtin` blueprint is never
//! cloned: the tenant administrator is a product-derived system role
//! ([`crate::role_product::sync_tenant_system_roles`]), not a wildcard copy.
//! The named bootstrap user receives the first tenant membership, which starts
//! with no role ids and is left role-less here: the tenant role sync derives the
//! product system roles, it never attaches one to a membership — that binding is
//! tenant-access wiring.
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
///   administrator blueprint marker. `builtin` means "never cloned", so this
///   blueprint materializes no tenant role: a tenant administrator is a
///   product-derived system role.
/// - `tpl-operator` — every enabled non-button menu node, `self` data scope: the
///   day-to-day operator clone a new tenant receives.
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
/// transaction (tenant row, root department, role clones of the non-builtin
/// blueprints, bootstrap membership), so no tenant can exist without its cloned
/// defaults.
pub async fn provision_new_tenant(
    catalog: &dyn CatalogStore,
    tenant: TenantRecord,
    product_ids: Vec<String>,
    bootstrap_user: Option<String>,
) -> Result<ProvisionedTenant, String> {
    // A tenant created before any blueprint existed still receives the defaults.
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

/// Clone any non-builtin blueprint a tenant is still missing (idempotent repair
/// for tenants created before a blueprint was added). Returns the tenant's roles.
///
/// A `builtin` blueprint is skipped like provisioning does: cloning it would
/// recreate the wildcard administrator role a tenant must not carry.
pub async fn ensure_tenant_role_clones(
    catalog: &dyn CatalogStore,
    tenant_id: &str,
) -> Result<Vec<crate::catalog::RoleRecord>, String> {
    ensure_role_templates(catalog).await?;
    let now = forge_auth::unix_now();
    let existing = catalog.list_roles(tenant_id.to_string()).await?;
    let mut roles = existing.clone();
    for template in catalog.list_role_templates().await? {
        if template.builtin {
            continue;
        }
        if roles
            .iter()
            .any(|role| role.source_template_id.as_deref() == Some(template.id.as_str()))
        {
            continue;
        }
        let role = template.clone_into_role(tenant_id, now);
        if roles.iter().any(|row| row.id == role.id) {
            continue;
        }
        catalog.save_role(role.clone()).await?;
        roles.push(role);
    }
    Ok(roles)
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
    async fn provisioning_clones_non_builtin_templates_with_provenance() {
        let catalog = MemoryCatalog::new();
        let provisioned =
            provision_new_tenant(&catalog, tenant("t1"), Vec::new(), Some("u1".into()))
                .await
                .unwrap();
        assert_eq!(
            provisioned.roles.len(),
            1,
            "only the non-builtin blueprint is cloned"
        );
        assert!(provisioned.roles.iter().all(
            |role| role.tenant_id.as_deref() == Some("t1") && role.source_template_id.is_some()
        ));
        assert!(provisioned.roles.iter().all(|role| !role.builtin));
        let membership = provisioned.bootstrap_membership.expect("tenant admin");
        assert_eq!(membership.tenant_id.as_deref(), Some("t1"));
        assert_eq!(membership.dept_id.as_deref(), Some("root-t1"));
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
        // The operator blueprint is seeded from the catalogue, so the clone
        // starts with a real grant to keep.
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
        let clone_id = format!("t1-{TEMPLATE_OPERATOR_ID}");
        let cloned = catalog
            .get_role("t1".into(), clone_id.clone())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cloned.menu_ids, vec!["system.users".to_string()]);
        let mut template = catalog
            .get_role_template(TEMPLATE_OPERATOR_ID.into())
            .await
            .unwrap()
            .unwrap();
        template.menu_ids = vec!["orders".into()];
        catalog.save_role_template(template).await.unwrap();
        let clone = catalog
            .get_role("t1".into(), clone_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(clone.menu_ids, cloned.menu_ids, "clone stays independent");
    }

    #[tokio::test]
    async fn tenant_roles_are_isolated_from_each_other() {
        let catalog = MemoryCatalog::new();
        provision_new_tenant(&catalog, tenant("t1"), Vec::new(), None)
            .await
            .unwrap();
        provision_new_tenant(&catalog, tenant("t2"), Vec::new(), None)
            .await
            .unwrap();
        assert_eq!(catalog.list_roles("t1".into()).await.unwrap().len(), 1);
        assert_eq!(catalog.list_roles("t2".into()).await.unwrap().len(), 1);
        assert!(catalog
            .get_role("t1".into(), format!("t2-{TEMPLATE_OPERATOR_ID}"))
            .await
            .unwrap()
            .is_none());
        // Re-running provisioning never duplicates a clone.
        let roles = ensure_tenant_role_clones(&catalog, "t1").await.unwrap();
        assert_eq!(roles.len(), 1);
    }
}
