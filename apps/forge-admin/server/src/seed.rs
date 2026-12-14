//! Idempotent product seed: admin role, root dept, admin user.
//!
//! Every row is created only when missing, and an existing row is merely
//! **repaired**: the RBAC v2 marks the runtime depends on (`builtin`,
//! `data_scope`, tenant / department attrs) are filled in when absent, never
//! overwritten. An operator edit therefore survives every restart, and a second
//! run writes nothing.

use forge_auth::{PasswordHasher, UserAccount, UserDirectory, UserStatus};
use forge_kernel::core::AttrMap;
use forge_module_messaging::{InboxFilter, InboxRecord, InboxStore};
use forge_module_messaging_api::Recipient;
use forge_module_system::dept_scope::{DEPT_ATTR, DEPT_SCOPE_ATTR};
use forge_module_system::{
    CatalogStore, DataScope, DeptRecord, RoleRecord, RoleStatus, UserProfileExtra, SCOPE_ATTR,
};

/// Seeded ids: the runtime, host tests and the docs reference these literally.
const ADMIN_ROLE_ID: &str = "role-admin";
const ROOT_DEPT_ID: &str = "root";
const DEFAULT_TENANT: &str = "default";
const ADMIN_USER_ID: &str = "admin";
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

/// Create the admin role/dept/user only when missing, so restarts never clobber
/// operator edits.
pub async fn seed_admin(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
    inbox: Option<&dyn InboxStore>,
) -> Result<(), String> {
    catalog.ensure_tenant(DEFAULT_TENANT.into()).await?;
    ensure_admin_role(catalog).await?;
    ensure_root_dept(catalog).await?;
    ensure_admin_user(users, catalog, hasher, seed_password).await?;
    ensure_welcome_message(inbox).await?;
    Ok(())
}

/// `role-admin` is the deployment-wide super administrator: `builtin` (a builtin
/// role materializes `*`), scope `all`, seeded once with timestamps.
async fn ensure_admin_role(catalog: &dyn CatalogStore) -> Result<(), String> {
    let now = now_unix();
    match catalog.get_role(ADMIN_ROLE_ID.into()).await? {
        None => {
            catalog
                .save_role(RoleRecord {
                    id: ADMIN_ROLE_ID.into(),
                    name: "Administrator".into(),
                    menu_ids: Vec::new(),
                    remark: Some("seed".into()),
                    data_scope: DataScope::All,
                    dept_ids: Vec::new(),
                    status: RoleStatus::Active,
                    sort: 0,
                    builtin: true,
                    created_at: now,
                    updated_at: now,
                })
                .await?;
        }
        Some(mut role) => {
            // Repairs only: name / menu grants / remark stay the operator's.
            let mut changed = false;
            if !role.builtin {
                role.builtin = true;
                changed = true;
            }
            if role.data_scope != DataScope::All {
                role.data_scope = DataScope::All;
                changed = true;
            }
            if role.created_at == 0 {
                role.created_at = now;
                changed = true;
            }
            if changed {
                role.updated_at = now;
                catalog.save_role(role).await?;
            }
        }
    }
    Ok(())
}

/// `root` belongs to the default tenant: in `FORGE_TENANT_MODE=required` the
/// seeded `admin` account must find a department in its tenant.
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
                    tenant_id: Some(DEFAULT_TENANT.into()),
                })
                .await?;
        }
        Some(mut dept) => {
            if dept.tenant_id.is_none() {
                dept.tenant_id = Some(DEFAULT_TENANT.into());
                catalog.save_dept(dept).await?;
            }
        }
    }
    Ok(())
}

async fn ensure_admin_user(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
) -> Result<(), String> {
    match users
        .find_by_id(ADMIN_USER_ID)
        .await
        .map_err(|e| e.to_string())?
    {
        None => {
            let password = hasher.hash(seed_password).map_err(|e| e.to_string())?;
            let attrs = AttrMap::new()
                .set(DEPT_ATTR, ROOT_DEPT_ID)
                .set(DEPT_SCOPE_ATTR, ROOT_DEPT_ID)
                .set("tenant", DEFAULT_TENANT)
                .set(SCOPE_ATTR, DataScope::All.as_str());
            users
                .save(UserAccount {
                    id: ADMIN_USER_ID.into(),
                    username: "admin".into(),
                    password,
                    status: UserStatus::Active,
                    permissions: vec!["*".into()],
                    perm_version: 1,
                    deleted: false,
                    attrs,
                    allowed_entries: vec!["admin".into()],
                    locale: "zh-CN".into(),
                })
                .await
                .map_err(|e| e.to_string())?;
            catalog
                .set_user_extra(
                    ADMIN_USER_ID.into(),
                    UserProfileExtra {
                        role_ids: vec![ADMIN_ROLE_ID.into()],
                        dept_id: Some(ROOT_DEPT_ID.into()),
                    },
                )
                .await?;
        }
        Some(mut account) => {
            // Tenant / department marks are filled only when absent (an operator
            // edit wins); `data_scope` is normalized because a super-admin
            // account is deployment-wide by definition. Password, permission
            // list, status and every other attr are the operator's.
            let mut attrs = std::mem::take(&mut account.attrs);
            let mut changed = false;
            if attrs.get(SCOPE_ATTR) != Some(DataScope::All.as_str()) {
                attrs.insert(SCOPE_ATTR, DataScope::All.as_str());
                changed = true;
            }
            changed |= fill_attr(&mut attrs, "tenant", DEFAULT_TENANT);
            changed |= fill_attr(&mut attrs, DEPT_ATTR, ROOT_DEPT_ID);
            changed |= fill_attr(&mut attrs, DEPT_SCOPE_ATTR, ROOT_DEPT_ID);
            account.attrs = attrs;
            if changed {
                users.save(account).await.map_err(|e| e.to_string())?;
            }
            let mut extra = catalog.get_user_extra(ADMIN_USER_ID.into()).await?;
            let mut extra_changed = false;
            if extra.role_ids.is_empty() {
                extra.role_ids = vec![ADMIN_ROLE_ID.into()];
                extra_changed = true;
            }
            if extra.dept_id.is_none() {
                extra.dept_id = Some(ROOT_DEPT_ID.into());
                extra_changed = true;
            }
            if extra_changed {
                catalog.set_user_extra(ADMIN_USER_ID.into(), extra).await?;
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

async fn ensure_welcome_message(inbox: Option<&dyn InboxStore>) -> Result<(), String> {
    let Some(store) = inbox else {
        return Ok(());
    };
    // Presence check, not an unread count: an operator who read (or deleted the
    // unread state of) the welcome notice on a v1 boot must not get a second one
    // when `AdminSeeder` v2 re-runs.
    let (existing, _, _) = store
        .page(
            &Recipient::operator(ADMIN_USER_ID),
            InboxFilter::page(0, 1).with_search(WELCOME_TITLE),
        )
        .await?;
    if !existing.is_empty() {
        return Ok(());
    }
    let mut record = InboxRecord::new(
        &Recipient::operator(ADMIN_USER_ID),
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
    catalog.ensure_tenant(TENANT_B.into()).await?;
    ensure_dept(catalog, TENANT_B_DEPT_ID, "Tenant B", Some(TENANT_B)).await?;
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
                    permissions: vec!["*".into()],
                    perm_version: 1,
                    deleted: false,
                    attrs,
                    allowed_entries: vec!["admin".into()],
                    locale: "zh-CN".into(),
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
            if changed {
                users.save(account).await.map_err(|e| e.to_string())?;
            }
        }
    }
    let mut extra = catalog.get_user_extra(TENANT_B_USER_ID.into()).await?;
    let mut changed = false;
    match extra.dept_id.as_deref() {
        Some(ROOT_DEPT_ID) | None => {
            extra.dept_id = Some(TENANT_B_DEPT_ID.into());
            changed = true;
        }
        Some(_) => {}
    }
    if extra.role_ids.is_empty() {
        extra.role_ids = vec![ADMIN_ROLE_ID.into()];
        changed = true;
    }
    if changed {
        catalog
            .set_user_extra(TENANT_B_USER_ID.into(), extra)
            .await?;
    }
    Ok(())
}

/// Create a department only when missing (an existing row keeps its name/sort).
async fn ensure_dept(
    catalog: &dyn CatalogStore,
    id: &str,
    name: &str,
    tenant_id: Option<&str>,
) -> Result<(), String> {
    if catalog.get_dept(id.into()).await?.is_some() {
        return Ok(());
    }
    catalog
        .save_dept(DeptRecord {
            id: id.into(),
            parent_id: None,
            name: name.into(),
            sort: 0,
            status: "active".into(),
            tenant_id: tenant_id.map(str::to_string),
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::seeders::{product_seed_registry, ProductSeedInput};
    use forge_auth::{default_hasher, MemoryUserDirectory, PlaintextPasswordHasher};
    use forge_data::{Executor, MemoryDatabase};
    use forge_kernel::core::NoopSessionInvalidation;
    use forge_module_system::{MemoryCatalog, MenuRecord, RoleRecord, SCOPE_DEPTS_ATTR};
    use std::sync::Arc;

    const PASSWORD: &str = "secret";

    async fn seed(catalog: &dyn CatalogStore, users: &dyn UserDirectory) {
        seed_admin(users, catalog, &PlaintextPasswordHasher, PASSWORD, None)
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
        let admin = position("forge.host.admin");
        assert!(menus < admin, "menus ({menus}) < admin ({admin})");
        assert_eq!(ordered[menus].version(), 12);
        assert_eq!(ordered[menus].checksum(), "v12-commerce-menus");
        assert_eq!(ordered[admin].version(), 2);
    }

    #[tokio::test]
    async fn fresh_seed_sets_builtin_role_scope_attrs_and_tenant_root() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        seed(&catalog, &users).await;

        let role = catalog
            .get_role(ADMIN_ROLE_ID.into())
            .await
            .unwrap()
            .expect("admin role");
        assert!(role.builtin, "role-admin must be builtin");
        assert_eq!(role.data_scope, DataScope::All);
        assert!(role.created_at > 0 && role.updated_at > 0, "timestamps");

        let root = catalog
            .get_dept(ROOT_DEPT_ID.into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(root.tenant_id.as_deref(), Some(DEFAULT_TENANT));

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        assert_eq!(admin.attrs.get("tenant"), Some(DEFAULT_TENANT));
        assert_eq!(admin.attrs.get(SCOPE_ATTR), Some("all"));
        assert_eq!(admin.attrs.get(DEPT_ATTR), Some(ROOT_DEPT_ID));
        assert_eq!(admin.attrs.get(DEPT_SCOPE_ATTR), Some(ROOT_DEPT_ID));

        let extra = catalog.get_user_extra(ADMIN_USER_ID.into()).await.unwrap();
        assert_eq!(extra.role_ids, vec![ADMIN_ROLE_ID.to_string()]);
        assert_eq!(extra.dept_id.as_deref(), Some(ROOT_DEPT_ID));

        // Second run is a no-op: the creation stamps are not rewritten.
        seed(&catalog, &users).await;
        let again = catalog
            .get_role(ADMIN_ROLE_ID.into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(again.updated_at, role.updated_at, "repair must not rewrite");
        assert_eq!(again.created_at, role.created_at);
    }

    #[tokio::test]
    async fn rerun_repairs_seeded_rows_without_clobbering_operator_edits() {
        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        catalog
            .save_role(RoleRecord {
                id: ADMIN_ROLE_ID.into(),
                name: "Administrator".into(),
                menu_ids: vec!["orders".into()],
                remark: Some("operator note".into()),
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
            })
            .await
            .unwrap();

        seed(&catalog, &users).await;

        let role = catalog
            .get_role(ADMIN_ROLE_ID.into())
            .await
            .unwrap()
            .unwrap();
        assert!(role.builtin, "existing admin role must be repaired");
        assert_eq!(role.data_scope, DataScope::All);
        // Operator-owned fields survive.
        assert_eq!(role.menu_ids, vec!["orders".to_string()]);
        assert_eq!(role.remark.as_deref(), Some("operator note"));

        let root = catalog
            .get_dept(ROOT_DEPT_ID.into())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(root.tenant_id.as_deref(), Some(DEFAULT_TENANT));

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        assert_eq!(admin.attrs.get(SCOPE_ATTR), Some("all"));
        assert_eq!(admin.attrs.get("tenant"), Some(DEFAULT_TENANT));
        assert_eq!(admin.attrs.get("note"), Some("hand edited"));
        // The repair never touches the credential or its version.
        assert_eq!(admin.perm_version, 7);
        assert_eq!(admin.password, PASSWORD);

        let extra = catalog.get_user_extra(ADMIN_USER_ID.into()).await.unwrap();
        assert_eq!(extra.role_ids, vec![ADMIN_ROLE_ID.to_string()]);
        assert_eq!(extra.dept_id.as_deref(), Some(ROOT_DEPT_ID));
    }

    #[tokio::test]
    async fn tenant_sample_gets_its_own_root_department() {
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

        let user = users
            .find_by_id(TENANT_B_USER_ID)
            .await
            .unwrap()
            .expect("tenant B user");
        assert_eq!(user.attrs.get("tenant"), Some(TENANT_B));
        assert_eq!(user.attrs.get(SCOPE_ATTR), Some("all"));
        assert_eq!(user.attrs.get(DEPT_ATTR), Some(TENANT_B_DEPT_ID));
        assert_eq!(user.attrs.get(DEPT_SCOPE_ATTR), Some(TENANT_B_DEPT_ID));

        let extra = catalog
            .get_user_extra(TENANT_B_USER_ID.into())
            .await
            .unwrap();
        assert_eq!(extra.dept_id.as_deref(), Some(TENANT_B_DEPT_ID));
        assert_eq!(extra.role_ids, vec![ADMIN_ROLE_ID.to_string()]);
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
            })
            .await
            .unwrap();
        catalog
            .set_user_extra(
                TENANT_B_USER_ID.into(),
                UserProfileExtra {
                    role_ids: vec![ADMIN_ROLE_ID.into()],
                    dept_id: Some(ROOT_DEPT_ID.into()),
                },
            )
            .await
            .unwrap();

        seed_tenant_sample_user(&users, &catalog, &PlaintextPasswordHasher, PASSWORD)
            .await
            .expect("repair");

        let user = users.find_by_id(TENANT_B_USER_ID).await.unwrap().unwrap();
        assert_eq!(user.attrs.get(DEPT_ATTR), Some(TENANT_B_DEPT_ID));
        assert_eq!(user.attrs.get(DEPT_SCOPE_ATTR), Some(TENANT_B_DEPT_ID));
        assert_eq!(user.attrs.get(SCOPE_ATTR), Some("all"));
        let extra = catalog
            .get_user_extra(TENANT_B_USER_ID.into())
            .await
            .unwrap();
        assert_eq!(extra.dept_id.as_deref(), Some(TENANT_B_DEPT_ID));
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
            })
            .await
            .unwrap();

        seed(&catalog, &users).await;

        let admin = users.find_by_id(ADMIN_USER_ID).await.unwrap().unwrap();
        assert_eq!(admin.attrs.get("tenant"), Some(DEFAULT_TENANT));
        assert_eq!(admin.attrs.get(DEPT_ATTR), Some(ROOT_DEPT_ID));
        assert_eq!(admin.attrs.get(DEPT_SCOPE_ATTR), Some(ROOT_DEPT_ID));
        // Untouched attrs (even a blank one the seed has no opinion on) survive,
        // and the credential version is not bumped by a repair.
        assert_eq!(admin.attrs.get("note"), Some(""));
        assert_eq!(admin.perm_version, 4);
    }

    #[tokio::test]
    async fn welcome_message_is_seeded_once_even_after_it_was_read() {
        use forge_module_messaging::MemoryInboxStore;

        let catalog = MemoryCatalog::new();
        let users = MemoryUserDirectory::new();
        let inbox = MemoryInboxStore::new();
        seed_admin(
            &users,
            &catalog,
            &PlaintextPasswordHasher,
            PASSWORD,
            Some(&inbox),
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

        // The operator reads it, then `AdminSeeder` v2 re-runs on the next boot:
        // an unread count of zero must not be read as "no welcome message yet".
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
            })
            .await
            .unwrap();
        catalog
            .set_user_extra(
                TENANT_B_USER_ID.into(),
                UserProfileExtra {
                    role_ids: vec![ADMIN_ROLE_ID.into()],
                    dept_id: Some("tenant-b-ops".into()),
                },
            )
            .await
            .unwrap();

        seed_tenant_sample_user(&users, &catalog, &PlaintextPasswordHasher, PASSWORD)
            .await
            .expect("repair");

        let user = users.find_by_id(TENANT_B_USER_ID).await.unwrap().unwrap();
        assert_eq!(user.attrs.get(DEPT_ATTR), Some("tenant-b-ops"));
        assert_eq!(user.attrs.get(DEPT_SCOPE_ATTR), Some("tenant-b-ops"));
        let extra = catalog
            .get_user_extra(TENANT_B_USER_ID.into())
            .await
            .unwrap();
        assert_eq!(extra.dept_id.as_deref(), Some("tenant-b-ops"));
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
            })
            .await
            .unwrap();
        catalog
            .set_user_extra(
                "ops-user".into(),
                UserProfileExtra {
                    role_ids: vec!["ops".into()],
                    dept_id: None,
                },
            )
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

        let second = forge_module_system::authz_sync::resync_all_users(&catalog, &users, &inv)
            .await
            .expect("second backfill");
        assert_eq!(second, 0, "re-running the backfill must change nothing");
    }
}

use forge_module_system::*;
