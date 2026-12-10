//! Idempotent product seed: admin role, root dept, admin user.

use forge_auth::{PasswordHasher, UserAccount, UserDirectory, UserStatus};
use forge_module_messaging::{InboxRecord, InboxStore};
use forge_module_system::{CatalogStore, DeptRecord, RoleRecord, UserProfileExtra};
use std::time::{SystemTime, UNIX_EPOCH};

/// Create the admin role/dept/user only when missing, so restarts never clobber
/// operator edits.
pub async fn seed_admin(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
    inbox: Option<&dyn InboxStore>,
) -> Result<(), String> {
    let role_id = "role-admin".to_string();
    if catalog.get_role(role_id.clone()).await?.is_none() {
        catalog
            .save_role(RoleRecord {
                id: role_id.clone(),
                name: "Administrator".into(),
                permissions: vec!["*".into()],
                menu_ids: Vec::new(),
                remark: Some("seed".into()),
            })
            .await?;
    }
    if catalog.get_dept("root".into()).await?.is_none() {
        catalog
            .save_dept(DeptRecord {
                id: "root".into(),
                parent_id: None,
                name: "总部".into(),
                sort: 0,
                status: "active".into(),
            })
            .await?;
    }

    let admin_id = "admin".to_string();
    if users
        .find_by_id(&admin_id)
        .await
        .map_err(|e| e.to_string())?
        .is_none()
    {
        let password = hasher.hash(seed_password).map_err(|e| e.to_string())?;
        let attrs = forge_kernel::core::AttrMap::new()
            .set(forge_module_system::dept_scope::DEPT_ATTR, "root")
            .set(forge_module_system::dept_scope::DEPT_SCOPE_ATTR, "root")
            .set("tenant", "default");
        users
            .save(UserAccount {
                id: admin_id.clone(),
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
                admin_id,
                UserProfileExtra {
                    role_ids: vec![role_id],
                    dept_id: Some("root".into()),
                },
            )
            .await?;
    }

    if let Some(store) = inbox {
        let unread = store
            .category_counts("admin")
            .await?
            .iter()
            .map(|c| c.unread)
            .sum::<u64>();
        if unread == 0 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            store
                .create(
                    InboxRecord::new(
                        "admin",
                        "欢迎使用 Forge Admin",
                        "系统管理、任务、文件与业务模块按 docs/STANDARDS.md 约定扩展。",
                        now,
                    )
                    .with_level("success")
                    .with_link("/"),
                )
                .await?;
        }
    }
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
    let role_id = "role-admin".to_string();
    let user_id = "tenant_b_admin".to_string();
    if users
        .find_by_id(&user_id)
        .await
        .map_err(|e| e.to_string())?
        .is_some()
    {
        return Ok(());
    }
    let password = hasher.hash(seed_password).map_err(|e| e.to_string())?;
    let attrs = forge_kernel::core::AttrMap::new()
        .set(forge_module_system::dept_scope::DEPT_ATTR, "root")
        .set(forge_module_system::dept_scope::DEPT_SCOPE_ATTR, "root")
        .set("tenant", "tenant-b");
    users
        .save(UserAccount {
            id: user_id.clone(),
            username: "tenant_b_admin".into(),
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
            user_id,
            UserProfileExtra {
                role_ids: vec![role_id],
                dept_id: Some("root".into()),
            },
        )
        .await?;
    Ok(())
}
