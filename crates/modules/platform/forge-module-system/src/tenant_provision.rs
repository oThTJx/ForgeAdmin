//! Tenant create provisioning (ADR-031 §3.3 / §5).
//!
//! A tenant create issues **no** role row: a tenant administrator is a
//! product-derived system role ([`crate::role_product::sync_tenant_system_roles`]
//! runs right after the tenant row is written) and its business roles are
//! operator-authored inside a product. The named bootstrap user receives the
//! first tenant membership, which starts with no role ids and is left role-less
//! here: the tenant role sync derives the product system roles, it never attaches
//! one to a membership — that binding is tenant-access wiring.

use crate::catalog::{CatalogStore, DeptRecord, ProvisionedTenant, TenantRecord, TenantStatus};
use crate::product_catalog::ProductCatalog;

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
    let tenant_id = tenant.id.clone();
    let provisioned = catalog
        .provision_tenant(tenant, product_ids, bootstrap_user)
        .await?;
    // Root department is created inside the transaction; make sure it exists for
    // every backend.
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

/// Every product id of the catalog, sorted — the assignment the reserved
/// single-mode tenant always holds.
///
/// Single mode has no tenant dimension: the deployment entitles every catalog
/// application, so the one tenant's assignment is a **derivation** of the
/// catalog (`[ProductCatalog::entries]` is sorted by id), never operator input.
pub fn single_tenant_product_ids(products: &ProductCatalog) -> Vec<String> {
    products
        .entries()
        .iter()
        .map(|product| product.id.clone())
        .collect()
}

/// Reconcile `forge_tenant_products` of the reserved single-mode tenant with
/// `product_ids`, creating the tenant row (active) when it is absent.
///
/// This is the single-tenant invariant's write: `default` holds every catalog
/// product. The seeds create the same row, but a boot without seeds must still
/// come up entitled, and a product create/delete moves the catalog under a
/// running deployment.
///
/// Idempotent by construction: an existing row keeps its name, status and
/// description, and neither the tenant row nor the assignment is written when
/// the stored assignment already equals `product_ids` — so a second boot (or a
/// repeated product write) performs no write and bumps no `updated_at`.
///
/// Returns whether anything was written.
pub async fn align_single_tenant_products(
    catalog: &dyn CatalogStore,
    product_ids: Vec<String>,
) -> Result<bool, String> {
    let tenant_id = forge_kernel::core::SINGLE_TENANT_ID;
    let mut desired = product_ids;
    desired.sort();
    desired.dedup();
    let now = forge_auth::unix_now();
    match catalog.get_tenant(tenant_id.to_string()).await? {
        Some(mut tenant) => {
            if catalog.list_tenant_products(tenant_id.to_string()).await? == desired {
                return Ok(false);
            }
            tenant.updated_at = now;
            catalog.update_tenant_with_products(tenant, desired).await?;
        }
        None => {
            catalog
                .update_tenant_with_products(
                    TenantRecord {
                        id: tenant_id.to_string(),
                        name: "Default".into(),
                        status: TenantStatus::Active,
                        description: None,
                        created_at: now,
                        updated_at: now,
                    },
                    desired,
                )
                .await?;
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{DeptStore, MemoryCatalog, RoleStore, TenantStatus, TenantStore};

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
        // No tenant role is issued: the administrator is the product-derived
        // system role, bound by tenant-access wiring, not by provisioning.
        assert!(
            catalog.list_roles("t1".into()).await.unwrap().is_empty(),
            "a tenant create issues no role row"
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

    /// One application per platform module: a product may only entitle apps the
    /// boot catalog knows.
    fn apps() -> crate::app_catalog::AppCatalog {
        use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
        use forge_kernel::module::{ModuleDescriptor, ModuleKind};
        let descriptors = vec![
            ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
            ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ];
        let surface = |owner: &str| {
            (
                owner.to_string(),
                ApplicationSurface {
                    title: owner.into(),
                    title_i18n: Default::default(),
                    icon: None,
                    sort: 1,
                    home_path: "/x".into(),
                    includes: ShellIncludes::default(),
                },
            )
        };
        crate::app_catalog::AppCatalog::build(
            &descriptors,
            &[
                surface("forge.module.system"),
                surface("forge.module.mall"),
            ],
        )
        .expect("apps")
    }

    fn platform_products(ids: &[&str]) -> ProductCatalog {
        let products = ids
            .iter()
            .map(|id| crate::product_catalog::Product {
                id: (*id).into(),
                title: (*id).into(),
                apps: vec![crate::app_catalog::PLATFORM_APP_KEY.into()],
                ..Default::default()
            })
            .collect();
        ProductCatalog::build(products, &apps()).expect("products")
    }

    #[tokio::test]
    async fn align_creates_the_reserved_tenant_holding_every_product() {
        let catalog = MemoryCatalog::new();
        let products = platform_products(&["commerce.suite", "platform.console"]);

        let written = align_single_tenant_products(
            &catalog,
            single_tenant_product_ids(&products),
        )
        .await
        .unwrap();

        assert!(written, "a missing tenant row is a write");
        let tenant = catalog
            .get_tenant(forge_kernel::core::SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .expect("reserved tenant created");
        assert_eq!(tenant.status, TenantStatus::Active);
        assert_eq!(
            catalog
                .list_tenant_products(forge_kernel::core::SINGLE_TENANT_ID.into())
                .await
                .unwrap(),
            vec!["commerce.suite".to_string(), "platform.console".to_string()],
            "the reserved tenant holds the whole catalog"
        );
    }

    #[tokio::test]
    async fn align_takes_an_existing_row_over_without_touching_its_fields() {
        let catalog = MemoryCatalog::new();
        let mut existing = tenant(forge_kernel::core::SINGLE_TENANT_ID);
        existing.name = "Operator named".into();
        existing.status = TenantStatus::Active;
        existing.updated_at = 7;
        catalog.save_tenant(existing).await.unwrap();

        align_single_tenant_products(&catalog, vec!["commerce.suite".into()])
            .await
            .unwrap();

        let stored = catalog
            .get_tenant(forge_kernel::core::SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .expect("tenant kept");
        assert_eq!(stored.name, "Operator named", "the row is not re-seeded");
        assert_ne!(stored.updated_at, 7, "a changed assignment is stamped");
    }

    #[tokio::test]
    async fn align_is_a_no_op_when_the_assignment_already_matches() {
        let catalog = MemoryCatalog::new();
        let products = platform_products(&["commerce.suite", "platform.console"]);
        align_single_tenant_products(&catalog, single_tenant_product_ids(&products))
            .await
            .unwrap();
        let mut settled = catalog
            .get_tenant(forge_kernel::core::SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .expect("tenant");
        settled.updated_at = 7;
        catalog.save_tenant(settled).await.unwrap();

        let written = align_single_tenant_products(
            &catalog,
            single_tenant_product_ids(&products),
        )
        .await
        .unwrap();

        assert!(!written, "an unchanged assignment is not a write");
        let after = catalog
            .get_tenant(forge_kernel::core::SINGLE_TENANT_ID.into())
            .await
            .unwrap()
            .expect("tenant");
        assert_eq!(after.updated_at, 7, "no-op boot keeps the row stamp");
    }

    #[tokio::test]
    async fn align_unassigns_a_product_the_catalog_dropped() {
        let catalog = MemoryCatalog::new();
        align_single_tenant_products(
            &catalog,
            vec!["commerce.suite".into(), "platform.console".into()],
        )
        .await
        .unwrap();

        align_single_tenant_products(&catalog, vec!["platform.console".into()])
            .await
            .unwrap();

        assert_eq!(
            catalog
                .list_tenant_products(forge_kernel::core::SINGLE_TENANT_ID.into())
                .await
                .unwrap(),
            vec!["platform.console".to_string()],
            "the reserved tenant follows the catalog exactly"
        );
    }
}
