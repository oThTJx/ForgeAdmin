//! Idempotent product seed: admin role, root dept, admin user.

use forge_auth::{PasswordHasher, UserAccount, UserDirectory, UserStatus};
use forge_plugin_system::{CatalogStore, DeptRecord, RoleRecord, UserProfileExtra};

/// Create the admin role/dept/user only when missing, so restarts never clobber
/// operator edits.
pub async fn seed_admin(
    users: &dyn UserDirectory,
    catalog: &dyn CatalogStore,
    hasher: &dyn PasswordHasher,
    seed_password: &str,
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
        if seed_password == "admin123" {
            eprintln!(
                "WARNING: admin seeded with the default password; set FORGE_ADMIN_PASSWORD before exposing this service"
            );
        }
        let password = hasher.hash(seed_password).map_err(|e| e.to_string())?;
        let attrs = forge_core::AttrMap::new()
            .set(forge_plugin_system::dept_scope::DEPT_ATTR, "root")
            .set(forge_plugin_system::dept_scope::DEPT_SCOPE_ATTR, "root");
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
    Ok(())
}
