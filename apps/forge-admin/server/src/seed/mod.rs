//! Idempotent product seed: root dept, tenant and the platform administrator.
//!
//! Every row is created only when missing, and an existing row is merely
//! **repaired**: the RBAC v2 marks the runtime depends on (`data_scope`, tenant
//! / department attrs) are filled in when absent, never overwritten. An
//! operator edit therefore survives every restart, and a second run writes
//! nothing.
mod admin;
mod bootstrap;
mod menus;
mod products;
mod registry;
mod samples;

pub use admin::{AdminSeeder, TenantDefaultNameSeeder};
pub use bootstrap::{BootstrapAccounts, OWNER_ROLE_ID};
pub use forge_module_system::{
    DEPLOY_READONLY_AUDIT_ID, DEPLOY_READONLY_SUPPORT_ID, DEPLOY_TENANT_PROVISIONER_ID,
};
pub use menus::MenusSeeder;
pub use products::ProductSeeder;
pub use registry::{product_seed_registry, ProductSeedInput};
pub use samples::{CrmSampleSeeder, TenantHostSampleSeeder};

use forge_auth::{PasswordHasher, UserAccount, UserDirectory, UserStatus};
use forge_kernel::core::AttrMap;
use forge_module_messaging::{InboxFilter, InboxRecord, InboxStore};
use forge_module_messaging_api::Recipient;
use forge_module_system::dept_scope::{DEPT_ATTR, DEPT_SCOPE_ATTR};
use forge_module_system::tenant_provision::provision_new_tenant;
use forge_module_system::{
    role_record_for_template, CatalogStore, DataScope, DeptRecord, MembershipStatus, RoleScope,
    TenantRecord, TenantStatus, UserTenantMembership, DEPLOYMENT_ROLE_TEMPLATES, SCOPE_ATTR,
};

/// Seeded ids: the runtime, host tests and the docs reference these literally.
///
/// Account A is a deployment principal (`is_super_admin` + deployment
/// membership). Single mode also seeds account B (default-tenant Owner).
const ROOT_DEPT_ID: &str = "root";
const DEFAULT_TENANT: &str = "default";
/// Second-tenant sample (gated by `FORGE_SEED_SAMPLES`).
const TENANT_B: &str = "tenant-b";
const TENANT_B_DEPT_ID: &str = "root-tenant-b";
const TENANT_B_USER_ID: &str = "tenant_b_admin";

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Fill `key` only when absent **or blank** (an operator edit always wins; an
/// empty string is not a value and is repaired) and report whether anything
/// changed, so a no-op repair performs no write.
fn fill_attr(attrs: &mut AttrMap, key: &str, value: &str) -> bool {
    if attrs
        .get(key)
        .is_some_and(|current| !current.trim().is_empty())
    {
        return false;
    }
    if attrs.get(key) == Some(value) {
        return false;
    }
    attrs.insert(key, value);
    true
}

/// Point a department attr at `value` when it is absent or still carries the
/// `from` placeholder (a stale `root` on a tenant-scoped account).
fn repoint_attr(attrs: &mut AttrMap, key: &str, from: &str, to: &str) -> bool {
    match attrs.get(key) {
        Some(current) if current != from => false,
        _ => {
            let changed = attrs.get(key) != Some(to);
            attrs.insert(key, to);
            changed
        }
    }
}

/// Create bootstrap accounts / Owner role only when missing, so restarts never
/// clobber operator edits. No legacy backfill: fresh DB → seed (design §4.4).
pub async fn seed_admin(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
    inbox: Option<&dyn InboxStore>,
    bootstrap: &BootstrapAccounts,
) -> Result<(), String> {
    catalog.ensure_tenant(DEFAULT_TENANT.into()).await?;
    ensure_root_dept(catalog).await?;
    ensure_deployment_role_templates(catalog).await?;
    ensure_admin_user(users, catalog, hasher, seed_password, bootstrap).await?;
    if bootstrap.seed_owner {
        ensure_owner_role(catalog).await?;
        ensure_owner_user(users, catalog, hasher, bootstrap).await?;
    }
    ensure_welcome_message(inbox, &bootstrap.admin_user).await?;
    Ok(())
}

/// Seed W2 deployment role presets when missing (never auto-bind users).
async fn ensure_deployment_role_templates(catalog: &dyn CatalogStore) -> Result<(), String> {
    let now = now_unix();
    for template in DEPLOYMENT_ROLE_TEMPLATES {
        if catalog
            .get_platform_role(template.id.into())
            .await?
            .is_some()
        {
            continue;
        }
        catalog
            .save_role(role_record_for_template(template, now))
            .await?;
    }
    Ok(())
}

/// `root` belongs to the default tenant: under `FORGE_TENANT_MODE=single|multi`
/// the seeded `admin` account must find a department in its tenant.
async fn ensure_root_dept(catalog: &dyn CatalogStore) -> Result<(), String> {
    match catalog.get_dept(ROOT_DEPT_ID.into()).await? {
        None => {
            catalog
                .save_dept(DeptRecord {
                    id: ROOT_DEPT_ID.into(),
                    parent_id: None,
                    name: "总部".into(),
                    sort: 0,
                    status: "active".into(),
                    data_scope: RoleScope::Tenant,
                    tenant_id: Some(DEFAULT_TENANT.into()),
                })
                .await?;
        }
        Some(mut dept) => {
            let mut dirty = false;
            if dept.tenant_id.is_none() {
                dept.tenant_id = Some(DEFAULT_TENANT.into());
                dirty = true;
            }
            if dept.data_scope != RoleScope::Tenant {
                dept.data_scope = RoleScope::Tenant;
                dirty = true;
            }
            if dirty {
                catalog.save_dept(dept).await?;
            }
        }
    }
    Ok(())
}

fn bootstrap_force_attr(force: bool) -> Option<(&'static str, &'static str)> {
    force.then_some(("must_change_password", "true"))
}

async fn ensure_admin_user(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
    bootstrap: &BootstrapAccounts,
) -> Result<(), String> {
    let admin_id = bootstrap.admin_user.as_str();
    match users
        .find_by_id(admin_id)
        .await
        .map_err(|e| e.to_string())?
    {
        None => {
            let password = hasher.hash(seed_password).map_err(|e| e.to_string())?;
            let mut attrs = AttrMap::new()
                .set(SCOPE_ATTR, DataScope::All.as_str())
                .set("email", bootstrap.admin_email.as_str());
            if let Some((key, value)) = bootstrap_force_attr(bootstrap.force_password_change) {
                attrs.insert(key, value);
            }
            users
                .save(UserAccount {
                    id: admin_id.into(),
                    username: bootstrap.admin_user.clone(),
                    password,
                    status: UserStatus::Active,
                    permissions: vec!["*".into()],
                    perm_version: 1,
                    deleted: false,
                    attrs,
                    allowed_entries: vec!["admin".into()],
                    locale: "zh-CN".into(),
                    is_super_admin: true,
                })
                .await
                .map_err(|e| e.to_string())?;
            ensure_deployment_membership(catalog, admin_id).await?;
        }
        Some(mut account) => {
            // Fresh-seed path only: when the account already exists, repair the
            // deployment shape (super_admin + deployment membership + email /
            // force-change attrs when blank). Password and other operator
            // edits win.
            let mut attrs = std::mem::take(&mut account.attrs);
            let mut changed = false;
            if attrs.get(SCOPE_ATTR) != Some(DataScope::All.as_str()) {
                attrs.insert(SCOPE_ATTR, DataScope::All.as_str());
                changed = true;
            }
            changed |= fill_attr(&mut attrs, "email", bootstrap.admin_email.as_str());
            if !account.is_super_admin {
                account.is_super_admin = true;
                changed = true;
            }
            account.attrs = attrs;
            if changed {
                users.save(account).await.map_err(|e| e.to_string())?;
            }
            // Drop any tenant-domain memberships (mutual exclusion) and ensure
            // the deployment membership row exists.
            for membership in catalog.list_memberships_for_user(admin_id.into()).await? {
                if membership.scope == RoleScope::Tenant {
                    if let Some(tenant) = membership.tenant_id {
                        catalog
                            .delete_membership(membership.user_id, tenant)
                            .await?;
                    }
                }
            }
            ensure_deployment_membership(catalog, admin_id).await?;
        }
    }
    Ok(())
}

async fn ensure_deployment_membership(
    catalog: &dyn CatalogStore,
    user_id: &str,
) -> Result<(), String> {
    let existing = catalog
        .list_memberships_for_user(user_id.into())
        .await?
        .into_iter()
        .find(|row| row.scope == RoleScope::Deployment);
    if existing.is_some() {
        return Ok(());
    }
    catalog
        .save_membership(UserTenantMembership {
            user_id: user_id.into(),
            scope: RoleScope::Deployment,
            tenant_id: None,
            role_ids: Vec::new(),
            dept_id: None,
            permissions: vec!["*".into()],
            status: MembershipStatus::Active,
            created_at_unix_ms: (now_unix() as i64).saturating_mul(1000),
        })
        .await?;
    Ok(())
}

async fn ensure_owner_role(catalog: &dyn CatalogStore) -> Result<(), String> {
    forge_module_system::ensure_owner_role(catalog, DEFAULT_TENANT)
        .await
        .map(|_| ())
}

async fn ensure_owner_user(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    bootstrap: &BootstrapAccounts,
) -> Result<(), String> {
    let owner_id = bootstrap.owner_user.as_str();
    match users
        .find_by_id(owner_id)
        .await
        .map_err(|e| e.to_string())?
    {
        None => {
            let password = hasher
                .hash(&bootstrap.owner_password)
                .map_err(|e| e.to_string())?;
            let mut attrs = AttrMap::new()
                .set(DEPT_ATTR, ROOT_DEPT_ID)
                .set(DEPT_SCOPE_ATTR, ROOT_DEPT_ID)
                .set("tenant", DEFAULT_TENANT)
                .set(SCOPE_ATTR, DataScope::All.as_str())
                .set("email", bootstrap.owner_email.as_str());
            if let Some((key, value)) = bootstrap_force_attr(bootstrap.force_password_change) {
                attrs.insert(key, value);
            }
            users
                .save(UserAccount {
                    id: owner_id.into(),
                    username: bootstrap.owner_user.clone(),
                    password,
                    status: UserStatus::Active,
                    permissions: Vec::new(),
                    perm_version: 1,
                    deleted: false,
                    attrs,
                    allowed_entries: vec!["admin".into()],
                    locale: "zh-CN".into(),
                    is_super_admin: false,
                })
                .await
                .map_err(|e| e.to_string())?;
        }
        Some(mut account) => {
            let mut attrs = std::mem::take(&mut account.attrs);
            let mut changed = false;
            changed |= fill_attr(&mut attrs, "email", bootstrap.owner_email.as_str());
            changed |= fill_attr(&mut attrs, "tenant", DEFAULT_TENANT);
            changed |= fill_attr(&mut attrs, DEPT_ATTR, ROOT_DEPT_ID);
            changed |= fill_attr(&mut attrs, DEPT_SCOPE_ATTR, ROOT_DEPT_ID);
            if attrs.get(SCOPE_ATTR) != Some(DataScope::All.as_str()) {
                attrs.insert(SCOPE_ATTR, DataScope::All.as_str());
                changed = true;
            }
            if account.is_super_admin {
                account.is_super_admin = false;
                changed = true;
            }
            account.attrs = attrs;
            if changed {
                users.save(account).await.map_err(|e| e.to_string())?;
            }
        }
    }
    ensure_owner_membership(catalog, owner_id).await?;
    Ok(())
}

async fn ensure_owner_membership(catalog: &dyn CatalogStore, owner_id: &str) -> Result<(), String> {
    let membership = catalog
        .get_membership(owner_id.into(), DEFAULT_TENANT.into())
        .await?;
    match membership {
        None => {
            catalog
                .save_membership(UserTenantMembership {
                    user_id: owner_id.into(),
                    scope: RoleScope::Tenant,
                    tenant_id: Some(DEFAULT_TENANT.into()),
                    role_ids: vec![OWNER_ROLE_ID.into()],
                    dept_id: Some(ROOT_DEPT_ID.into()),
                    permissions: Vec::new(),
                    status: MembershipStatus::Active,
                    created_at_unix_ms: (now_unix() as i64).saturating_mul(1000),
                })
                .await?;
        }
        Some(mut row) => {
            let mut changed = false;
            if !row.role_ids.iter().any(|id| id == OWNER_ROLE_ID) {
                row.role_ids.push(OWNER_ROLE_ID.into());
                changed = true;
            }
            if row.dept_id.as_deref().is_none_or(|d| d.trim().is_empty()) {
                row.dept_id = Some(ROOT_DEPT_ID.into());
                changed = true;
            }
            if changed {
                catalog.save_membership(row).await?;
            }
        }
    }
    Ok(())
}

/// Welcome notice seeded into the admin inbox. The title doubles as the
/// presence marker: it is unique enough that a keyword lookup finds the row the
/// seed itself created, whether read or unread.
const WELCOME_TITLE: &str = "欢迎使用 Forge Admin";
const WELCOME_BODY: &str = "系统管理、任务、文件与业务模块按 docs/STANDARDS.md 约定扩展。";
const WELCOME_SOURCE: &str = "forge.host.admin.seed";

async fn ensure_welcome_message(
    inbox: Option<&dyn InboxStore>,
    admin_user_id: &str,
) -> Result<(), String> {
    let Some(store) = inbox else {
        return Ok(());
    };
    // Presence check, not an unread count: an operator who read (or deleted the
    // unread state of) the welcome notice on a v1 boot must not get a second one
    // when `AdminSeeder` re-runs.
    let (existing, _, _) = store
        .page(
            &Recipient::operator(admin_user_id),
            InboxFilter::page(0, 1).with_search(WELCOME_TITLE),
        )
        .await?;
    if !existing.is_empty() {
        return Ok(());
    }
    let mut record = InboxRecord::new(
        &Recipient::operator(admin_user_id),
        WELCOME_TITLE,
        WELCOME_BODY,
        now_unix(),
    )
    .with_level("success")
    .with_link("/");
    record.source_module = Some(WELCOME_SOURCE.into());
    store.create(record).await?;
    Ok(())
}

/// Second-tenant host sample (`tenant_b_admin` / `tenant=tenant-b`).
/// Gated by `FORGE_SEED_SAMPLES` via the product seeder registry.
pub async fn seed_tenant_sample_user(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
) -> Result<(), String> {
    // Provisioning writes the tenant row, its products, the root department and
    // the first tenant-administrator membership in one transaction, and issues
    // no role row.
    let tenant_row = catalog
        .get_tenant(TENANT_B.into())
        .await?
        .unwrap_or(TenantRecord {
            id: TENANT_B.into(),
            name: "Tenant B".into(),
            status: TenantStatus::Active,
            description: None,
            created_at: now_unix(),
            updated_at: now_unix(),
        });
    // Ensure the user row exists before provisioning the tenant membership:
    // `forge_user_tenants.user_id` is a foreign key to `forge_users`.
    match users
        .find_by_id(TENANT_B_USER_ID)
        .await
        .map_err(|e| e.to_string())?
    {
        None => {
            let password = hasher.hash(seed_password).map_err(|e| e.to_string())?;
            let attrs = AttrMap::new()
                .set(DEPT_ATTR, TENANT_B_DEPT_ID)
                .set(DEPT_SCOPE_ATTR, TENANT_B_DEPT_ID)
                .set("tenant", TENANT_B)
                .set(SCOPE_ATTR, DataScope::All.as_str());
            users
                .save(UserAccount {
                    id: TENANT_B_USER_ID.into(),
                    username: TENANT_B_USER_ID.into(),
                    password,
                    status: UserStatus::Active,
                    // The wildcard belongs to the `is_super_admin` flag only. The
                    // membership is role-less until a product system role is
                    // granted, and a role-less membership grants no permission.
                    permissions: Vec::new(),
                    perm_version: 1,
                    deleted: false,
                    attrs,
                    allowed_entries: vec!["admin".into()],
                    locale: "zh-CN".into(),

                    is_super_admin: false,
                })
                .await
                .map_err(|e| e.to_string())?;
        }
        Some(mut account) => {
            // Earlier samples pointed the tenant-B account at the `root`
            // department; move it onto its own tenant root (and fill the v2
            // marks) without touching anything else.
            let mut attrs = std::mem::take(&mut account.attrs);
            let mut changed = repoint_attr(&mut attrs, DEPT_ATTR, ROOT_DEPT_ID, TENANT_B_DEPT_ID);
            changed |= repoint_attr(&mut attrs, DEPT_SCOPE_ATTR, ROOT_DEPT_ID, TENANT_B_DEPT_ID);
            changed |= fill_attr(&mut attrs, "tenant", TENANT_B);
            // Builtin holder: the scope is deployment-wide by definition.
            if attrs.get(SCOPE_ATTR) != Some(DataScope::All.as_str()) {
                attrs.insert(SCOPE_ATTR, DataScope::All.as_str());
                changed = true;
            }
            account.attrs = attrs;
            // A sample may still carry `*` on a non-super account. The wildcard is
            // the `is_super_admin` flag only, so the repair drops it; the account
            // stays role-less until a product system role is granted.
            if account.permissions.iter().any(|perm| perm == "*") {
                account.permissions.clear();
                changed = true;
            }
            if changed {
                users.save(account).await.map_err(|e| e.to_string())?;
            }
        }
    }
    // The tenant create transaction also seeds the first tenant-administrator
    // membership. That membership carries no role id: the administrator identity
    // is a product-derived tenant system role.
    let mut product_ids: Vec<String> = catalog
        .list_products()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|product| product.id)
        .collect();
    product_ids.sort();
    product_ids.dedup();
    provision_new_tenant(
        catalog,
        tenant_row,
        product_ids,
        Some(TENANT_B_USER_ID.to_string()),
    )
    .await?;
    // Repair the sample membership without clobbering operator edits: only a
    // stale `root` placeholder is rewritten.
    let mut membership = match catalog
        .get_membership(TENANT_B_USER_ID.into(), TENANT_B.into())
        .await?
    {
        Some(row) => row,
        None => UserTenantMembership {
            user_id: TENANT_B_USER_ID.into(),
            scope: RoleScope::Tenant,
            tenant_id: Some(TENANT_B.into()),
            role_ids: Vec::new(),
            dept_id: None,
            permissions: Vec::new(),
            status: MembershipStatus::Active,
            created_at_unix_ms: (now_unix() as i64).saturating_mul(1000),
        },
    };
    let mut changed = false;
    match membership.dept_id.as_deref() {
        Some(ROOT_DEPT_ID) | None => {
            membership.dept_id = Some(TENANT_B_DEPT_ID.into());
            changed = true;
        }
        Some(_) => {}
    }
    if changed {
        catalog.save_membership(membership).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::{product_seed_registry, ProductSeedInput};
    use forge_auth::{default_hasher, MemoryUserDirectory, PlaintextPasswordHasher};
    use forge_data::{Executor, MemoryDatabase};
    use forge_kernel::core::NoopSessionInvalidation;
    use forge_module_system::{
        DeptStore, MembershipStore, MemoryCatalog, MenuRecord, MenuStore, RoleRecord, RoleStore,
        SCOPE_DEPTS_ATTR,
    };
    use std::sync::Arc;

    const PASSWORD: &str = "secret";
    const ADMIN_USER_ID: &str = "admin";
    const OWNER_USER_ID: &str = "owner";

    async fn seed(catalog: &dyn CatalogStore, users: &dyn UserDirectory) {
        seed_admin(
            users,
            catalog,
            &PlaintextPasswordHasher,
            PASSWORD,
            None,
            &BootstrapAccounts::for_test(PASSWORD),
        )
        .await
        .expect("seed admin");
    }

    async fn seed_with(
        catalog: &dyn CatalogStore,
        users: &dyn UserDirectory,
        bootstrap: &BootstrapAccounts,
    ) {
        seed_admin(
            users,
            catalog,
            &PlaintextPasswordHasher,
            PASSWORD,
            None,
            bootstrap,
        )
        .await
        .expect("seed admin");
    }

    #[test]
    fn menu_seeder_runs_before_the_admin_seed() {
        let registry = product_seed_registry(ProductSeedInput {
            admin_password: PASSWORD.into(),
            catalog: Arc::new(MemoryCatalog::new()),
            users: Arc::new(MemoryUserDirectory::new()),
            hasher: default_hasher(),
            inbox: None,
            menus: Vec::new(),
            active_owner_ids: Vec::new(),
            db: Arc::new(MemoryDatabase::new()) as Arc<dyn Executor>,
            seed_samples: true,
            bootstrap: BootstrapAccounts::for_test(PASSWORD),
        })
        .expect("registry");
        let ordered = registry.ordered();
        let position = |id: &str| {
            ordered
                .iter()
                .position(|seeder| seeder.id() == id)
                .unwrap_or_else(|| panic!("seeder {id} is not registered"))
        };
        let menus = position("forge.module.system.menus");
        let products = position("forge.host.products");
        let admin = position("forge.host.admin");
        let sample = position("forge.host.tenant-sample");
        assert!(menus < products, "menus ({menus}) < products ({products})");
        assert!(products < admin, "products ({products}) < admin ({admin})");
        assert_eq!(ordered[menus].version(), 15);
        assert_eq!(
            ordered[menus].checksum(),
            "v15-product-capped-empty-role-grant"
        );
        assert_eq!(ordered[products].version(), 2);
        assert_eq!(
            ordered[products].checksum(),
            "v2-product-features-capability-menu-ids"
        );
        assert_eq!(ordered[admin].version(), 4);
        assert_eq!(ordered[admin].checksum(), "v4-deploy-role-templates");
        // v4 adds deployment role templates; a ledger stuck on v3 would skip
        // them, so a downgrade of this version or checksum is a regression.
        assert_eq!(ordered[sample].version(), 3);
        assert_eq!(ordered[sample].checksum(), "v3-single-admin-no-wildcard");
    }

    #[tokio::test]
    async fn fresh_seed_writes_deployment_admin_and_owner() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        seed(&catalog, &users).await;

        let roles = catalog.list_roles(DEFAULT_TENANT.into()).await.unwrap();
        assert_eq!(roles.len(), 1, "Owner role only: {roles:?}");
        assert_eq!(roles[0].id, OWNER_ROLE_ID);
        assert!(roles[0].system);

        let platform = catalog.list_platform_roles().await.unwrap();
        let template_ids: Vec<_> = platform.iter().map(|r| r.id.as_str()).collect();
        assert!(
            template_ids.contains(&DEPLOY_TENANT_PROVISIONER_ID),
            "{template_ids:?}"
        );
        assert!(template_ids.contains(&DEPLOY_READONLY_SUPPORT_ID));
        assert!(template_ids.contains(&DEPLOY_READONLY_AUDIT_ID));
        assert!(
            platform
                .iter()
                .all(|r| r.system && r.scope == RoleScope::Deployment),
            "{platform:?}"
        );
        // Templates must not be auto-bound to the bootstrap admin.
        let admin_membership = catalog
            .get_platform_membership(ADMIN_USER_ID.into())
            .await
            .unwrap()
            .expect("admin deployment membership");
        assert!(
            admin_membership.role_ids.is_empty(),
            "templates stay unbound: {:?}",
            admin_membership.role_ids
        );

        let root = catalog
            .get_dept(ROOT_DEPT_ID.into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(root.tenant_id.as_deref(), Some(DEFAULT_TENANT));

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        assert!(admin.is_super_admin, "seed operator authority is the flag");
        assert_eq!(admin.attrs.get("email"), Some("admin@forge.local"));
        assert_eq!(admin.attrs.get(SCOPE_ATTR), Some("all"));
        assert!(admin.attrs.get("tenant").is_none());
        let admin_memberships = catalog
            .list_memberships_for_user(ADMIN_USER_ID.into())
            .await
            .unwrap();
        assert_eq!(admin_memberships.len(), 1);
        assert_eq!(admin_memberships[0].scope, RoleScope::Deployment);
        assert!(admin_memberships[0].tenant_id.is_none());

        let owner = users.find_by_id(OWNER_USER_ID).await.unwrap().unwrap();
        assert!(!owner.is_super_admin);
        assert_eq!(owner.attrs.get("email"), Some("owner@forge.local"));
        let owner_membership = catalog
            .get_membership(OWNER_USER_ID.into(), DEFAULT_TENANT.into())
            .await
            .unwrap()
            .expect("owner membership");
        assert_eq!(owner_membership.role_ids, vec![OWNER_ROLE_ID.to_string()]);

        // Second run is a no-op: still exactly one Owner role.
        seed(&catalog, &users).await;
        assert_eq!(
            catalog
                .list_roles(DEFAULT_TENANT.into())
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn multi_mode_skips_owner_account() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        let mut bootstrap = BootstrapAccounts::for_test(PASSWORD);
        bootstrap.seed_owner = false;
        seed_with(&catalog, &users, &bootstrap).await;

        assert!(users.find_by_id(OWNER_USER_ID).await.unwrap().is_none());
        assert!(catalog
            .list_roles(DEFAULT_TENANT.into())
            .await
            .unwrap()
            .is_empty());
        assert!(users.find_by_id(ADMIN_USER_ID).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn force_password_change_stamps_both_accounts() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        let mut bootstrap = BootstrapAccounts::for_test(PASSWORD);
        bootstrap.force_password_change = true;
        seed_with(&catalog, &users, &bootstrap).await;

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        assert_eq!(admin.attrs.get("must_change_password"), Some("true"));
        let owner = users.find_by_id(OWNER_USER_ID).await.unwrap().unwrap();
        assert_eq!(owner.attrs.get("must_change_password"), Some("true"));
    }

    #[tokio::test]
    async fn rerun_repairs_seeded_rows_without_clobbering_operator_edits() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        // An operator-authored role row: the seed never issues, repairs or
        // rewrites a role any more.
        catalog
            .save_role(RoleRecord {
                id: "ops".into(),
                tenant_id: Some(DEFAULT_TENANT.into()),
                name: "Ops".into(),
                menu_ids: vec!["orders".into()],
                remark: Some("operator note".into()),
                data_scope: DataScope::Dept,
                ..RoleRecord::default()
            })
            .await
            .unwrap();
        catalog
            .save_dept(DeptRecord {
                id: ROOT_DEPT_ID.into(),
                parent_id: None,
                name: "总部".into(),
                sort: 0,
                status: "active".into(),
                data_scope: RoleScope::Tenant,
                tenant_id: None,
            })
            .await
            .unwrap();
        users
            .save(UserAccount {
                id: ADMIN_USER_ID.into(),
                username: "admin".into(),
                password: PASSWORD.into(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 7,
                deleted: false,
                attrs: AttrMap::new()
                    .set("note", "hand edited")
                    // A narrowed scope on a super-admin account is normalized.
                    .set(SCOPE_ATTR, "self"),
                allowed_entries: vec!["admin".into()],
                locale: "zh-CN".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();

        seed(&catalog, &users).await;

        let roles = catalog.list_roles(DEFAULT_TENANT.into()).await.unwrap();
        let ops = roles.iter().find(|role| role.id == "ops").expect("ops");
        assert_eq!(ops.data_scope, DataScope::Dept);
        assert_eq!(ops.menu_ids, vec!["orders".to_string()]);
        assert_eq!(ops.remark.as_deref(), Some("operator note"));
        assert!(
            roles.iter().any(|role| role.id == OWNER_ROLE_ID),
            "Owner role must be seeded: {roles:?}"
        );

        let root = catalog
            .get_dept(ROOT_DEPT_ID.into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(root.tenant_id.as_deref(), Some(DEFAULT_TENANT));

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        assert_eq!(admin.attrs.get(SCOPE_ATTR), Some("all"));
        assert_eq!(admin.attrs.get("note"), Some("hand edited"));
        assert_eq!(admin.attrs.get("email"), Some("admin@forge.local"));
        assert!(admin.is_super_admin);
        // The repair never touches the credential or its version.
        assert_eq!(admin.perm_version, 7);
        assert_eq!(admin.password, PASSWORD);
        let memberships = catalog
            .list_memberships_for_user(ADMIN_USER_ID.into())
            .await
            .unwrap();
        assert!(
            memberships
                .iter()
                .any(|row| row.scope == RoleScope::Deployment),
            "deployment membership must exist: {memberships:?}"
        );
    }

    #[tokio::test]
    async fn tenant_sample_gets_its_own_root_department_and_no_roles() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        seed(&catalog, &users).await;
        seed_tenant_sample_user(&users, &catalog, &PlaintextPasswordHasher, PASSWORD)
            .await
            .expect("tenant sample");
        // A second run must neither duplicate nor rewrite the sample.
        seed_tenant_sample_user(&users, &catalog, &PlaintextPasswordHasher, PASSWORD)
            .await
            .expect("second tenant sample");

        let dept = catalog
            .get_dept(TENANT_B_DEPT_ID.into())
            .await
            .unwrap()
            .expect("tenant B root dept");
        assert_eq!(dept.tenant_id.as_deref(), Some(TENANT_B));

        // Provisioning issues no role row for the sample tenant either.
        assert!(catalog
            .list_roles(TENANT_B.into())
            .await
            .unwrap()
            .is_empty());

        let user = users
            .find_by_id(TENANT_B_USER_ID)
            .await
            .unwrap()
            .expect("tenant B user");
        assert_eq!(user.attrs.get("tenant"), Some(TENANT_B));
        assert_eq!(user.attrs.get(SCOPE_ATTR), Some("all"));
        assert_eq!(user.attrs.get(DEPT_ATTR), Some(TENANT_B_DEPT_ID));
        assert_eq!(user.attrs.get(DEPT_SCOPE_ATTR), Some(TENANT_B_DEPT_ID));
        assert!(
            user.permissions.is_empty(),
            "the sample account carries no wildcard (that flag is `is_super_admin` only): {:?}",
            user.permissions
        );

        // The first tenant administrator membership starts with no role: its
        // authority is the product-derived tenant system role.
        let membership = catalog
            .get_membership(TENANT_B_USER_ID.into(), TENANT_B.into())
            .await
            .unwrap()
            .expect("tenant B membership");
        assert_eq!(membership.dept_id.as_deref(), Some(TENANT_B_DEPT_ID));
        assert!(membership.role_ids.is_empty());
        assert!(membership.permissions.is_empty());
    }

    #[tokio::test]
    async fn tenant_b_account_moves_onto_its_own_department() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        seed(&catalog, &users).await;
        // v1 sample row: pointing at `root`, no v2 marks.
        users
            .save(UserAccount {
                id: TENANT_B_USER_ID.into(),
                username: TENANT_B_USER_ID.into(),
                password: PASSWORD.into(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new()
                    .set(DEPT_ATTR, ROOT_DEPT_ID)
                    .set(DEPT_SCOPE_ATTR, ROOT_DEPT_ID)
                    .set("tenant", TENANT_B),
                allowed_entries: vec!["admin".into()],
                locale: "zh-CN".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();
        catalog
            .save_membership(forge_module_system::active_membership(
                TENANT_B_USER_ID,
                TENANT_B,
                vec!["stale-role".into()],
                Some(ROOT_DEPT_ID.into()),
            ))
            .await
            .unwrap();

        seed_tenant_sample_user(&users, &catalog, &PlaintextPasswordHasher, PASSWORD)
            .await
            .expect("repair");

        let user = users.find_by_id(TENANT_B_USER_ID).await.unwrap().unwrap();
        assert_eq!(user.attrs.get(DEPT_ATTR), Some(TENANT_B_DEPT_ID));
        assert_eq!(user.attrs.get(DEPT_SCOPE_ATTR), Some(TENANT_B_DEPT_ID));
        assert_eq!(user.attrs.get(SCOPE_ATTR), Some("all"));
        assert!(
            user.permissions.is_empty(),
            "a stray wildcard on the sample account is repaired away: {:?}",
            user.permissions
        );
        let membership = catalog
            .get_membership(TENANT_B_USER_ID.into(), TENANT_B.into())
            .await
            .unwrap()
            .expect("membership");
        assert_eq!(membership.dept_id.as_deref(), Some(TENANT_B_DEPT_ID));
    }

    #[tokio::test]
    async fn blank_attrs_are_repaired_not_treated_as_present() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        // A v1 account can carry empty strings for the tenant / department marks
        // (`Some("")`); those are not values and must be repaired.
        users
            .save(UserAccount {
                id: ADMIN_USER_ID.into(),
                username: "admin".into(),
                password: PASSWORD.into(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 4,
                deleted: false,
                attrs: AttrMap::new()
                    .set("tenant", "")
                    .set(DEPT_ATTR, " ")
                    .set("note", ""),
                allowed_entries: vec!["admin".into()],
                locale: "zh-CN".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();

        seed(&catalog, &users).await;

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        // Deployment principal: email + scope repaired; blank tenant/dept are
        // not refilled (control shell does not use them).
        assert_eq!(admin.attrs.get("email"), Some("admin@forge.local"));
        assert_eq!(admin.attrs.get(SCOPE_ATTR), Some("all"));
        assert_eq!(admin.attrs.get("tenant"), Some(""));
        assert_eq!(admin.attrs.get(DEPT_ATTR), Some(" "));
        // Untouched attrs (even a blank one the seed has no opinion on) survive,
        // and the credential version is not bumped by a repair.
        assert_eq!(admin.attrs.get("note"), Some(""));
        assert_eq!(admin.perm_version, 4);
        assert!(admin.is_super_admin);
    }

    #[tokio::test]
    async fn welcome_message_is_seeded_once_even_after_it_was_read() {
        use forge_module_messaging::MemoryInboxStore;

        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        let inbox = MemoryInboxStore::new();
        let bootstrap = BootstrapAccounts::for_test(PASSWORD);
        seed_admin(
            &users,
            &catalog,
            &PlaintextPasswordHasher,
            PASSWORD,
            Some(&inbox),
            &bootstrap,
        )
        .await
        .expect("first seed");
        let (rows, total, _) = inbox
            .page(
                &Recipient::operator(ADMIN_USER_ID),
                InboxFilter::page(0, 10),
            )
            .await
            .unwrap();
        assert_eq!(total, 1, "one welcome notice");
        assert_eq!(rows[0].title, WELCOME_TITLE);
        assert_eq!(rows[0].source_module.as_deref(), Some(WELCOME_SOURCE));

        // The operator reads it, then the seeder re-runs on the next boot: an
        // unread count of zero must not be read as "no welcome message yet".
        inbox
            .mark_all_read(&Recipient::operator(ADMIN_USER_ID), now_unix())
            .await
            .unwrap();
        seed_admin(
            &users,
            &catalog,
            &PlaintextPasswordHasher,
            PASSWORD,
            Some(&inbox),
            &bootstrap,
        )
        .await
        .expect("re-run");
        let (_, total, unread) = inbox
            .page(
                &Recipient::operator(ADMIN_USER_ID),
                InboxFilter::page(0, 10),
            )
            .await
            .unwrap();
        assert_eq!(total, 1, "re-run must not duplicate the welcome notice");
        assert_eq!(unread, 0, "the read state is untouched");

        // A v1 notice (no `source_module`) is still recognised by its title.
        let existing_inbox = MemoryInboxStore::new();
        existing_inbox
            .create(InboxRecord::new(
                &Recipient::operator(ADMIN_USER_ID),
                WELCOME_TITLE,
                WELCOME_BODY,
                now_unix(),
            ))
            .await
            .unwrap();
        seed_admin(
            &users,
            &catalog,
            &PlaintextPasswordHasher,
            PASSWORD,
            Some(&existing_inbox),
            &bootstrap,
        )
        .await
        .expect("existing inbox seed");
        let (_, total, _) = existing_inbox
            .page(
                &Recipient::operator(ADMIN_USER_ID),
                InboxFilter::page(0, 10),
            )
            .await
            .unwrap();
        assert_eq!(total, 1, "a existing welcome row is not duplicated either");
    }

    #[tokio::test]
    async fn operator_chosen_tenant_b_department_is_not_repointed() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        seed(&catalog, &users).await;
        // The tenant-B account was moved to a real (non-root) department by an
        // operator; the seed repair only rewrites the stale `root` placeholder.
        users
            .save(UserAccount {
                id: TENANT_B_USER_ID.into(),
                username: TENANT_B_USER_ID.into(),
                password: PASSWORD.into(),
                status: UserStatus::Active,
                permissions: vec!["*".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new()
                    .set(DEPT_ATTR, "tenant-b-ops")
                    .set(DEPT_SCOPE_ATTR, "tenant-b-ops")
                    .set("tenant", TENANT_B)
                    .set(SCOPE_ATTR, DataScope::All.as_str()),
                allowed_entries: vec!["admin".into()],
                locale: "zh-CN".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();
        catalog
            .save_membership(forge_module_system::active_membership(
                TENANT_B_USER_ID,
                TENANT_B,
                vec!["tenant-b-ops-role".into()],
                Some("tenant-b-ops".into()),
            ))
            .await
            .unwrap();

        seed_tenant_sample_user(&users, &catalog, &PlaintextPasswordHasher, PASSWORD)
            .await
            .expect("repair");

        let user = users.find_by_id(TENANT_B_USER_ID).await.unwrap().unwrap();
        assert_eq!(user.attrs.get(DEPT_ATTR), Some("tenant-b-ops"));
        assert_eq!(user.attrs.get(DEPT_SCOPE_ATTR), Some("tenant-b-ops"));
        let membership = catalog
            .get_membership(TENANT_B_USER_ID.into(), TENANT_B.into())
            .await
            .unwrap()
            .expect("membership");
        assert_eq!(membership.dept_id.as_deref(), Some("tenant-b-ops"));
    }

    #[tokio::test]
    async fn user_backfill_writes_once_then_reports_zero() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        seed(&catalog, &users).await;
        // A granted role plus a holder whose materialized authorization is stale
        // (no permission codes, no scope attr) — the upgrade state the backfill
        // exists for.
        catalog
            .save_menu(MenuRecord {
                id: "orders".into(),
                title: "Orders".into(),
                menu_type: "menu".into(),
                permission: Some("orders.access".into()),
                ..MenuRecord::default()
            })
            .await
            .unwrap();
        catalog
            .save_role(RoleRecord {
                id: "ops".into(),
                tenant_id: Some(DEFAULT_TENANT.into()),
                name: "Ops".into(),
                menu_ids: vec!["orders".into()],
                ..RoleRecord::default()
            })
            .await
            .unwrap();
        users
            .save(UserAccount {
                id: "ops-user".into(),
                username: "ops".into(),
                password: PASSWORD.into(),
                status: UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec!["admin".into()],
                locale: "zh-CN".into(),

                is_super_admin: false,
            })
            .await
            .unwrap();
        catalog
            .save_membership(forge_module_system::active_membership(
                "ops-user",
                DEFAULT_TENANT,
                vec!["ops".into()],
                None,
            ))
            .await
            .unwrap();

        let inv = NoopSessionInvalidation;
        let first = forge_module_system::authz_sync::resync_all_users(&catalog, &users, &inv)
            .await
            .expect("first backfill");
        assert_eq!(first, 1, "only the stale account is rewritten");
        let ops = users.find_by_id("ops-user").await.unwrap().unwrap();
        assert_eq!(ops.permissions, vec!["orders.access".to_string()]);
        assert_eq!(ops.attrs.get(SCOPE_ATTR), Some("self"));
        assert_eq!(ops.attrs.get(SCOPE_DEPTS_ATTR), None);
        assert_eq!(ops.perm_version, 2);
        let membership = catalog
            .get_membership("ops-user".into(), DEFAULT_TENANT.into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(membership.permissions, vec!["orders.access".to_string()]);

        let second = forge_module_system::authz_sync::resync_all_users(&catalog, &users, &inv)
            .await
            .expect("second backfill");
        assert_eq!(second, 0, "re-running the backfill must change nothing");
    }
}
